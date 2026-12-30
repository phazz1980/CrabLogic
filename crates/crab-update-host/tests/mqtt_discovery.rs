use crab_update::mqtt_discovery::{Board, Topics};
use crab_update_host::{mqtt::Config, mqtt_discovery::discover_profile};
use p256::ecdsa::SigningKey;
use rumqttc::{Client, Event, MqttOptions, Packet, QoS, RecvTimeoutError, Transport};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn config(dir: &Path, cert: &str, client_id: &str) -> Config {
    Config {
        host: "localhost".into(),
        port: std::fs::read_to_string(dir.join("port"))
            .unwrap()
            .trim()
            .parse()
            .unwrap(),
        client_id: client_id.into(),
        ca_pem: std::fs::read(dir.join("ca.crt")).unwrap(),
        client_cert_pem: std::fs::read(dir.join(format!("{cert}.crt"))).unwrap(),
        client_key_pem: std::fs::read(dir.join(format!("{cert}.key"))).unwrap(),
    }
}
#[test]
#[ignore = "requires isolated TLS broker fixture; run specs/modular-master-ota/broker/test.ps1"]
fn tls_broker_discovers_multiple_boards() {
    let dir = std::path::PathBuf::from(std::env::var("CRAB_MQTT_TEST_DIR").unwrap());
    let (ready_tx, ready_rx) = mpsc::channel();
    let mut tasks = Vec::new();
    let mut pins = BTreeMap::new();
    for (cert, id, secret) in [
        ("device", "test-board", 1),
        ("device2", "board-two", 2),
        ("unknown", "unknown-board", 3),
    ] {
        let config = config(&dir, cert, id);
        let key = SigningKey::from_slice(&[secret; 32]).unwrap();
        if cert != "unknown" {
            pins.insert(id.into(), *key.verifying_key());
        }
        let ready = ready_tx.clone();
        tasks.push(std::thread::spawn(move || {
            let topic = Topics::new("test-scope").unwrap();
            let board = Board {
                id: id.into(),
                name: format!("Плата {id}"),
                chip: "esp32c6".into(),
                version: "2.5.12".into(),
                build_id: "test".into(),
                capabilities: "ota".into(),
            };
            let mut opts = MqttOptions::new(config.client_id, config.host, config.port);
            opts.set_transport(Transport::tls(
                config.ca_pem,
                Some((config.client_cert_pem, config.client_key_pem)),
                None,
            ));
            opts.set_keep_alive(Duration::from_secs(10));
            let (client, mut conn) = Client::new(opts, 8);
            let stop = Instant::now() + Duration::from_secs(12);
            let mut sent = false;
            let mut remaining = 0;
            while Instant::now() < stop {
                match conn.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) => client
                        .try_subscribe(topic.request.clone(), QoS::AtLeastOnce)
                        .unwrap(),
                    Ok(Ok(Event::Incoming(Packet::SubAck(_)))) => ready.send(()).unwrap(),
                    Ok(Ok(Event::Incoming(Packet::Publish(p))))
                        if p.topic == topic.request && !p.retain && !sent =>
                    {
                        let nonce = topic.parse_request(&p.payload).unwrap();
                        let reply = board.sign(&topic, nonce, &key).unwrap();
                        let dest = topic.response(&board.id).unwrap();
                        // Replay from another challenge must be discarded even if correctly signed.
                        let stale = board.sign(&topic, [0x39; 32], &key).unwrap();
                        client
                            .try_publish(dest.clone(), QoS::AtLeastOnce, false, stale)
                            .unwrap();
                        client
                            .try_publish(dest.clone(), QoS::AtLeastOnce, false, reply.clone())
                            .unwrap();
                        client
                            .try_publish(dest, QoS::AtLeastOnce, false, reply)
                            .unwrap();
                        remaining = 3;
                        sent = true;
                    }
                    Ok(Ok(Event::Incoming(Packet::PubAck(_)))) if sent => {
                        remaining -= 1;
                        if remaining == 0 {
                            return;
                        }
                    }
                    Ok(Ok(_)) | Err(RecvTimeoutError::Timeout) => {}
                    other => panic!("test board MQTT unexpectedly disconnected: {other:?}"),
                }
            }
            panic!("test board timeout")
        }));
    }
    for _ in 0..3 {
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let pins: BTreeMap<String, String> = pins
        .into_iter()
        .map(|(id, key)| {
            (
                id,
                key.to_encoded_point(false)
                    .as_bytes()
                    .iter()
                    .map(|v| format!("{v:02x}"))
                    .collect(),
            )
        })
        .collect();
    let profile = serde_json::json!({
        "host":"localhost", "port":config(&dir,"publisher","discovery-editor").port,
        "client_id":"discovery-editor","scope":"test-scope",
        "ca_pem":"ca.crt","client_cert_pem":"publisher.crt","client_key_pem":"publisher.key","pins":pins
    });
    let config_file = dir.join("mqtt-discovery.json");
    std::fs::write(&config_file, serde_json::to_vec(&profile).unwrap()).unwrap();
    let result = discover_profile(&config_file).unwrap();
    for task in tasks {
        task.join().unwrap();
    }
    assert_eq!(result.len(), 3);
    assert_eq!(result.iter().filter(|r| r.verified).count(), 2);
    assert!(result
        .iter()
        .any(|r| r.board.id == "unknown-board" && !r.verified));
    assert!(result
        .iter()
        .any(|r| r.board.id == "board-two" && r.verified));
}
