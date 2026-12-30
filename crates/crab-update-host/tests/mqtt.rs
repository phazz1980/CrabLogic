use crab_update::engine::{Engine, Grant, ReceiverPolicy, State};
use crab_update::fake_flash::FakeFlash;
use crab_update::preflight::{Inventory, Rights};

use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};

fn inventory() -> Inventory {
    Inventory {
        board_id: "test-board".into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: "ota8-v1".into(),
        profile_id: "full".into(),
        runtime: "idf53".into(),
        flash_bytes: 8 << 20,
        core_version: "1.0.0".into(),
        core_build_id: "old".into(),
        core_sha256: [0; 32],
        core_abi: 1,
        service_abi: 1,
        security_epoch: 1,
        sequence: 1,
        core_slot_bytes: 1 << 20,
        core_rollback_available: true,
        component_staging_bytes: 1 << 20,
        rollback_reserve_bytes: 4096,
        allowed_capabilities: vec!["web".into()],
        transport: "mqtt".into(),
        metadata_free_bytes: 4096,
        metadata_required_bytes: 256,
        previous_core: None,
        previous_components: vec![],
        running_slot: crab_update::preflight::Slot::A,
        ota_state: crab_update::preflight::OtaState::Valid,
        transaction: None,
        components: vec![],
        transaction_active: false,
    }
}
fn key() -> SigningKey {
    SigningKey::from_bytes((&[7u8; 32]).into()).unwrap()
}
fn manifest(payload: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let hash = Sha256::digest(payload)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let bytes = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":"ota8-v1","flash_min_bytes":8388608,"profile_id":"full",
        "runtime":"idf53","core":null,"signing_key_id":"test",
        "components":[{"id":"web.resources","version":"1.0.0","build_id":"new",
        "kind":"resource","core_abi_min":1,"core_abi_max":1,"service_abi":1,
        "dependencies":[],"capabilities":["web"],"size":payload.len(),
        "sha256":hash,"file":"web.bin"}]
    }))
    .unwrap();
    let sig: Signature = key().sign(&bytes);
    (bytes, sig.to_bytes().to_vec())
}
fn grant() -> Grant<'static> {
    Grant {
        board_id: "test-board",
        session: 42,
        maintenance: true,
        rights: Rights {
            authenticated: true,
            core: true,
            components: true,
        },
    }
}

#[test]
fn fragments_replay_and_authorization() {
    use crab_update::mqtt::{packet, Receiver};
    use crab_update::transport::Frame;
    let inv = inventory();
    let vk = *key().verifying_key();
    let policy = ReceiverPolicy {
        inventory: &inv,
        key_id: "test",
        key: &vk,
    };
    let (manifest, signature) = manifest(b"test");
    let mut engine = Engine::new(FakeFlash::default(), 4, 100);
    let mut receiver = Receiver::new("test-board", [9; 16]).unwrap();
    let cmd = receiver.topics().cmd.clone();
    let challenge = [3; 32];
    let request = crab_update::mqtt::inventory_request(42, [9; 16], challenge).unwrap();
    let device_key = SigningKey::from_bytes((&[8u8; 32]).into()).unwrap();
    receiver
        .inventory_response(&request, grant(), &inv, &device_key)
        .unwrap();
    let bytes = packet(
        42,
        crab_update::mqtt::begin_nonce([9; 16], challenge, inv.fingerprint_v1().unwrap()),
        &Frame::Begin {
            manifest,
            signature,
            selected: vec![],
        },
    )
    .unwrap();
    let n = bytes.len();
    assert!(receiver
        .fragment(
            &cmd,
            &bytes[..10],
            0,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            0
        )
        .unwrap()
        .is_none());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes[10..],
            10,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            0
        )
        .unwrap()
        .is_some());
    assert_eq!(engine.state(), State::Receiving);
    assert!(receiver
        .fragment(&cmd, &bytes, 0, n, true, 1, &mut engine, policy, grant(), 1)
        .is_err());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            n,
            false,
            0,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .unwrap()
        .is_some());
    let wrong = packet(42, [8; 16], &Frame::Status { session: 42 }).unwrap();
    assert!(receiver
        .fragment(
            &cmd,
            &wrong,
            0,
            wrong.len(),
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes[..10],
            5,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    engine.tick(100).unwrap_err();
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            101
        )
        .unwrap()
        .is_some());
}

#[test]
#[ignore = "Запускается через broker/test.ps1"]
fn tls_broker_signed_push_reconnect() {
    use crab_update::mqtt::Receiver;
    use crab_update_host::mqtt::{Config, Publisher, Source};
    use rumqttc::{Client, Event, MqttOptions, Packet, QoS, Transport};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use std::time::{Duration, Instant};
    let dir = std::path::PathBuf::from(std::env::var_os("CRAB_MQTT_TEST_DIR").unwrap());
    let read = |s: &str| std::fs::read(dir.join(s)).unwrap();
    let port: u16 = std::fs::read_to_string(dir.join("port"))
        .unwrap()
        .parse()
        .unwrap();
    let mut options = MqttOptions::new("device-test", "127.0.0.1", port);
    options.set_transport(Transport::tls(
        read("ca.crt"),
        Some((read("device.crt"), read("device.key"))),
        None,
    ));
    let (client, mut connection) = Client::new(options, 32);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_worker = stop.clone();
    let reboot = Arc::new(AtomicBool::new(false));
    let reboot_worker = reboot.clone();
    let worker = std::thread::spawn(move || {
        let inv = inventory();
        let vk = *key().verifying_key();
        let policy = ReceiverPolicy {
            inventory: &inv,
            key_id: "test",
            key: &vk,
        };
        let mut receiver = Receiver::new("test-board", [9; 16]).unwrap();
        let mut engine = Engine::new(
            FakeFlash {
                healthy: true,
                ..Default::default()
            },
            512,
            30_000,
        );
        let mut snapshot_inv = inv.clone();
        let mut local_grant = grant();
        let mut booted = false;
        let start = Instant::now();
        let mut last_status = Instant::now() - Duration::from_secs(1);
        let mut connected = false;
        while !stop_worker.load(Ordering::Acquire) {
            if reboot_worker.load(Ordering::Acquire) && !booted {
                assert_eq!(engine.state(), State::PendingHealth);
                let old =
                    std::mem::replace(&mut engine, Engine::new(FakeFlash::default(), 512, 30_000));
                let mut flash = old.into_flash();
                flash.reboot();
                engine = Engine::new(flash, 512, 30_000);
                engine.recover_pending(0).unwrap();
                engine.complete_health(1).unwrap();
                snapshot_inv.sequence = 2;
                snapshot_inv.security_epoch = 2;
                snapshot_inv
                    .components
                    .push(crab_update::preflight::Installed {
                        id: "web.resources".into(),
                        build_id: "new".into(),
                        version: "1.0.0".into(),
                        sha256: Sha256::digest(vec![0x7e; 1600]).into(),
                        core_abi_min: 1,
                        core_abi_max: 1,
                        service_abi: 1,
                    });
                receiver = Receiver::new("test-board", [8; 16]).unwrap();
                local_grant.session = 43;
                local_grant.maintenance = false;
                booted = true;
                last_status = Instant::now() - Duration::from_secs(1);
            }
            match connection.recv_timeout(Duration::from_millis(30)) {
                Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) => {
                    connected = true;
                    receiver.reset_fragments();
                    client
                        .try_subscribe(receiver.topics().cmd.clone(), QoS::AtLeastOnce)
                        .unwrap();
                    client
                        .try_subscribe(receiver.topics().data.clone(), QoS::AtLeastOnce)
                        .unwrap();
                    last_status = Instant::now() - Duration::from_secs(1);
                }
                Ok(Ok(Event::Incoming(Packet::Publish(p)))) => {
                    if p.topic == receiver.topics().cmd
                        && !p.retain
                        && p.qos == QoS::AtLeastOnce
                        && crab_update::mqtt::is_inventory_request(&p.payload)
                    {
                        let device_key = SigningKey::from_bytes((&[8u8; 32]).into()).unwrap();
                        for chunk in receiver
                            .inventory_response(&p.payload, local_grant, &snapshot_inv, &device_key)
                            .unwrap()
                        {
                            client
                                .try_publish(
                                    receiver.topics().status.clone(),
                                    QoS::AtLeastOnce,
                                    false,
                                    chunk,
                                )
                                .unwrap();
                        }
                        continue;
                    }
                    if let Ok(Some(reply)) = receiver.fragment(
                        &p.topic,
                        &p.payload,
                        0,
                        p.payload.len(),
                        p.retain,
                        if p.qos == QoS::AtLeastOnce { 1 } else { 0 },
                        &mut engine,
                        policy,
                        local_grant,
                        start.elapsed().as_millis() as u64,
                    ) {
                        client
                            .try_publish(reply.topic, QoS::AtLeastOnce, false, reply.payload)
                            .unwrap();
                    }
                }
                Ok(Err(_)) => {
                    connected = false;
                    receiver.reset_fragments();
                }
                _ => {}
            }
            if connected && last_status.elapsed() >= Duration::from_millis(250) {
                let reply = receiver
                    .snapshot(&engine, local_grant, &snapshot_inv)
                    .unwrap();
                client
                    .try_publish(reply.topic, QoS::AtLeastOnce, false, reply.payload)
                    .unwrap();
                last_status = Instant::now();
            }
        }
        assert!(booted);
        engine.into_flash()
    });
    let mut publisher = Publisher::connect_pinned(
        Config {
            host: "127.0.0.1".into(),
            port,
            client_id: "publisher-test".into(),
            ca_pem: read("ca.crt"),
            client_cert_pem: read("publisher.crt"),
            client_key_pem: read("publisher.key"),
        },
        "test-board",
        *SigningKey::from_bytes((&[8u8; 32]).into())
            .unwrap()
            .verifying_key(),
    )
    .unwrap();
    let payload = vec![0x7e; 1600];
    let (manifest, signature) = manifest(&payload);
    let plan = crab_update_host::direct::plan(
        &inventory(),
        &manifest,
        &signature,
        "test",
        key().verifying_key(),
        grant().rights,
        &[],
    )
    .unwrap();
    let mut old = inventory();
    old.sequence = 0;
    let stale = crab_update_host::direct::plan(
        &old,
        &manifest,
        &signature,
        "test",
        key().verifying_key(),
        grant().rights,
        &[],
    )
    .unwrap();
    let mut reader = std::io::Cursor::new(&payload);
    assert!(publisher
        .push(
            &stale,
            &mut [Source {
                id: "web.resources",
                size: payload.len() as u32,
                reader: &mut reader,
            }]
        )
        .is_err());
    assert_eq!(reader.position(), 0);
    for (id, size, data) in [
        ("wrong.id", payload.len(), payload.clone()),
        ("web.resources", payload.len() - 1, payload.clone()),
        ("web.resources", payload.len(), vec![0; payload.len()]),
        (
            "web.resources",
            payload.len(),
            vec![0x7e; payload.len() + 1],
        ),
        (
            "web.resources",
            payload.len(),
            vec![0x7e; payload.len() - 1],
        ),
    ] {
        let mut invalid = std::io::Cursor::new(data);
        assert!(publisher
            .push(
                &plan,
                &mut [Source {
                    id,
                    size: size as u32,
                    reader: &mut invalid,
                }]
            )
            .is_err());
        assert_eq!(invalid.position(), 0);
    }
    assert!(publisher.push(&plan, &mut []).is_err());
    publisher
        .push(
            &plan,
            &mut [Source {
                id: "web.resources",
                size: payload.len() as u32,
                reader: &mut reader,
            }],
        )
        .unwrap();
    // Broker must reject an unauthorized topic and retained publications.
    for (topic, retained) in [
        ("crablogic/v1/device/test-board/update/status", false),
        ("crablogic/v1/device/test-board/update/cmd", true),
    ] {
        let mut options = MqttOptions::new("negative-test", "127.0.0.1", port);
        options.set_transport(Transport::tls(
            read("ca.crt"),
            Some((read("publisher.crt"), read("publisher.key"))),
            None,
        ));
        let (client, mut connection) = Client::new(options, 8);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut sent = false;
        let mut denied = false;
        while Instant::now() < deadline {
            match connection.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) if !sent => {
                    client
                        .try_publish(topic, QoS::AtLeastOnce, retained, b"bad".to_vec())
                        .unwrap();
                    sent = true;
                }
                Ok(Err(_)) if sent => {
                    denied = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(denied, "broker did not reject {topic}");
    }
    reboot.store(true, Ordering::Release);
    publisher
        .wait_health(&plan, Duration::from_secs(5))
        .unwrap();
    stop.store(true, Ordering::Release);
    let flash = worker.join().unwrap();
    assert_eq!(flash.active["web.resources"], payload);
}
