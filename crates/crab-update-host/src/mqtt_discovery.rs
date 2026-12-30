//! One bounded, explicit search over an enrolled management MQTT broker.
use crate::mqtt::Config;
use crab_update::mqtt_discovery::{self as wire, Board, Topics};
use p256::ecdsa::VerifyingKey;
use rumqttc::{
    Client, ConnectReturnCode, Connection, Event, MqttOptions, Packet, QoS, RecvTimeoutError,
    SubscribeReasonCode, Transport,
};
use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

const MAX_PINNED: usize = 128;
const MAX_UNKNOWN: usize = 32;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Found {
    pub board: Board,
    /// Discovery does not grant management permissions. A separate verified
    /// inventory and authorization are needed for every write.
    pub verified: bool,
}
fn failure() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "MQTT discovery connection failed",
    )
}
struct Collector<'a> {
    topics: Topics,
    challenge: [u8; 32],
    pins: &'a BTreeMap<String, VerifyingKey>,
    found: BTreeMap<String, Found>,
    unknown: usize,
}
impl Collector<'_> {
    fn push(&mut self, topic: &str, payload: &[u8], retained: bool, qos: QoS) {
        if retained || qos != QoS::AtLeastOnce {
            return;
        }
        let Some(id) = self.topics.response_id(topic) else {
            return;
        };
        if self.found.contains_key(id) {
            return;
        }
        let pin = self.pins.get(id);
        if pin.is_none() && self.unknown >= MAX_UNKNOWN {
            return;
        }
        if let Ok((board, verified)) =
            wire::decode(&self.topics, topic, self.challenge, payload, pin)
        {
            if !verified {
                self.unknown += 1;
            }
            self.found.insert(id.to_owned(), Found { board, verified });
        }
    }
    fn finish(self) -> Vec<Found> {
        let mut results: Vec<_> = self.found.into_values().collect();
        results.sort_by(|a, b| {
            b.verified
                .cmp(&a.verified)
                .then(a.board.id.cmp(&b.board.id))
        });
        results
    }
}
fn recv(connection: &mut Connection, deadline: Instant) -> io::Result<Option<Event>> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Ok(None);
    }
    match connection.recv_timeout(remaining.min(Duration::from_millis(250))) {
        Ok(Ok(e)) => Ok(Some(e)),
        Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => Err(failure()),
        Err(RecvTimeoutError::Timeout) => Ok(None),
    }
}
/// Connect with mutual TLS, wait for the broker's successful subscription ACK,
/// publish a fresh challenge (not retained), and collect bounded live replies.
/// On disconnect fail the search instead of returning a stale online list.
pub fn discover(
    config: Config,
    scope: &str,
    pins: &BTreeMap<String, VerifyingKey>,
    collect: Duration,
) -> io::Result<Vec<Found>> {
    if config.host.is_empty()
        || config.port == 0
        || config.client_id.is_empty()
        || config.ca_pem.is_empty()
        || config.client_cert_pem.is_empty()
        || config.client_key_pem.is_empty()
        || pins.len() > MAX_PINNED
        || !(Duration::from_secs(1)..=Duration::from_secs(10)).contains(&collect)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut options = MqttOptions::new(config.client_id, config.host, config.port);
    options.set_transport(Transport::tls(
        config.ca_pem,
        Some((config.client_cert_pem, config.client_key_pem)),
        None,
    ));
    discover_options(options, scope, pins, collect)
}

/// Controller's existing plain broker settings; discovery signatures still
/// pin known devices. No TLS credentials or extra broker profile required.
pub fn discover_controller_broker(
    broker: crate::mqtt_stream::Broker,
    pins: &BTreeMap<String, VerifyingKey>,
) -> io::Result<Vec<Found>> {
    if broker.host.is_empty() || broker.port==0 || broker.host.contains("://") { return Err(io::ErrorKind::InvalidInput.into()); }
    let mut b=[0;12];getrandom::getrandom(&mut b).map_err(|_|failure())?;
    let id=format!("clfind-{}",b.iter().map(|x|format!("{x:02x}")).collect::<String>());
    let mut options=MqttOptions::new(id,broker.host,broker.port);
    if !broker.user.is_empty(){options.set_credentials(broker.user,broker.password);}
    discover_options(options,"ota",pins,Duration::from_secs(4))
}
fn discover_options(
    mut options:MqttOptions,scope:&str,pins:&BTreeMap<String,VerifyingKey>,collect:Duration,
)->io::Result<Vec<Found>>{
    if pins.len()>MAX_PINNED || !(Duration::from_secs(1)..=Duration::from_secs(10)).contains(&collect) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let topics = Topics::new(scope)?;
    for id in pins.keys() {
        topics.response(id)?;
    }
    options.set_keep_alive(Duration::from_secs(10));
    options.set_clean_session(true);
    options.set_max_packet_size(2048, 2048);
    let (client, mut connection) = Client::new(options, 8);
    let handshake = Instant::now() + Duration::from_secs(5);
    let mut connected = false;
    let mut subscribed = false;
    while Instant::now() < handshake {
        match recv(&mut connection, handshake)? {
            Some(Event::Incoming(Packet::ConnAck(ack)))
                if !connected && ack.code == ConnectReturnCode::Success && !ack.session_present =>
            {
                connected = true;
                client
                    .try_subscribe(topics.responses.clone(), QoS::AtLeastOnce)
                    .map_err(|_| failure())?;
            }
            Some(Event::Incoming(Packet::SubAck(ack))) if connected => {
                if ack.return_codes.as_slice() != [SubscribeReasonCode::Success(QoS::AtLeastOnce)] {
                    return Err(failure());
                }
                subscribed = true;
                break;
            }
            Some(Event::Incoming(Packet::ConnAck(_))) => return Err(failure()),
            _ => {}
        }
    }
    if !subscribed {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let mut challenge = [0; 32];
    getrandom::getrandom(&mut challenge).map_err(|_| failure())?;
    client
        .try_publish(
            topics.request.clone(),
            QoS::AtLeastOnce,
            false,
            topics.request(challenge)?.to_vec(),
        )
        .map_err(|_| failure())?;
    let end = Instant::now() + collect;
    let mut collector = Collector {
        topics,
        challenge,
        pins,
        found: BTreeMap::new(),
        unknown: 0,
    };
    while Instant::now() < end {
        match recv(&mut connection, end)? {
            Some(Event::Incoming(Packet::Publish(p))) => {
                collector.push(&p.topic, &p.payload, p.retain, p.qos)
            }
            Some(Event::Incoming(Packet::ConnAck(_))) => return Err(failure()),
            _ => {}
        }
    }
    Ok(collector.finish())
}

/// A locally provisioned management profile. Keys are read only in the
/// native host, never through the frontend or from a project file.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    host: String,
    port: u16,
    client_id: String,
    scope: String,
    ca_pem: std::path::PathBuf,
    client_cert_pem: std::path::PathBuf,
    client_key_pem: std::path::PathBuf,
    #[serde(default)]
    pins: BTreeMap<String, String>,
}

fn read_bounded(path: &std::path::Path, max: usize) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut buffer = Vec::new();
    std::fs::File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut buffer)?;
    if buffer.is_empty() || buffer.len() > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(buffer)
}

/// Load a trusted local profile selected out of band by the operator.
pub fn discover_profile(path: &std::path::Path) -> io::Result<Vec<Found>> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "invalid MQTT discovery profile");
    let profile: Profile =
        serde_json::from_slice(&read_bounded(path, 64 * 1024)?).map_err(|_| bad())?;
    if profile.pins.len() > MAX_PINNED
        || profile.client_id.is_empty()
        || profile.client_id.len() > 96
        || profile.host.is_empty()
        || profile.host.len() > 253
        || profile.host.contains(['/', '@', '?', '#'])
    {
        return Err(bad());
    }
    let base = path.parent().ok_or_else(bad)?;
    let mut pins = BTreeMap::new();
    for (id, value) in profile.pins {
        if value.len() != 130 || !value.starts_with("04") {
            return Err(bad());
        }
        let bytes: Vec<u8> = (0..value.len())
            .step_by(2)
            .map(|n| {
                value
                    .get(n..n + 2)
                    .and_then(|v| u8::from_str_radix(v, 16).ok())
                    .ok_or_else(bad)
            })
            .collect::<io::Result<_>>()?;
        let key = VerifyingKey::from_sec1_bytes(&bytes).map_err(|_| bad())?;
        pins.insert(id, key);
    }
    let config = Config {
        host: profile.host,
        port: profile.port,
        client_id: profile.client_id,
        ca_pem: read_bounded(&base.join(profile.ca_pem), 32 * 1024)?,
        client_cert_pem: read_bounded(&base.join(profile.client_cert_pem), 32 * 1024)?,
        client_key_pem: read_bounded(&base.join(profile.client_key_pem), 32 * 1024)?,
    };
    discover(config, &profile.scope, &pins, Duration::from_secs(4))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board(id: &str) -> Board {
        Board {
            id: id.into(),
            name: id.into(),
            chip: "esp32c6".into(),
            version: "2.5.12".into(),
            build_id: "a".into(),
            capabilities: "debug".into(),
        }
    }
    #[test]
    fn known_device_not_displaced_by_unknown_or_forgery() {
        let t = Topics::new("scope").unwrap();
        let k = p256::ecdsa::SigningKey::from_slice(&[1; 32]).unwrap();
        let wrong = p256::ecdsa::SigningKey::from_slice(&[2; 32]).unwrap();
        let pins = BTreeMap::from([("known".into(), *k.verifying_key())]);
        let mut c = Collector {
            topics: t.clone(),
            challenge: [7; 32],
            pins: &pins,
            found: BTreeMap::new(),
            unknown: 0,
        };
        for n in 0..MAX_UNKNOWN + 4 {
            let b = board(&format!("unknown-{n}"));
            let packet = b.sign(&t, [7; 32], &wrong).unwrap();
            c.push(
                &t.response(&b.id).unwrap(),
                &packet,
                false,
                QoS::AtLeastOnce,
            );
        }
        let b = board("known");
        let topic = t.response(&b.id).unwrap();
        c.push(
            &topic,
            &b.sign(&t, [7; 32], &wrong).unwrap(),
            false,
            QoS::AtLeastOnce,
        );
        let valid = b.sign(&t, [7; 32], &k).unwrap();
        c.push(&topic, &valid, true, QoS::AtLeastOnce);
        c.push(&topic, &valid, false, QoS::AtMostOnce);
        assert!(!c.found.contains_key("known"));
        c.push(&topic, &valid, false, QoS::AtLeastOnce);
        c.push(&topic, &valid, false, QoS::AtLeastOnce);
        let result = c.finish();
        assert_eq!(result.len(), MAX_UNKNOWN + 1);
        assert_eq!(
            result[0],
            Found {
                board: b,
                verified: true
            }
        );
        assert!(result[1..].iter().all(|r| !r.verified));
    }
}
