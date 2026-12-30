//! Bounded device-local recovery configuration. No network/export API.
use alloc::{string::String, vec::Vec};

pub const MAX_BLOB: usize = 512;
const MAGIC: &[u8; 4] = b"CRC1";
pub const VERSION: u16 = 1;

// Deliberately no Debug implementation: credentials must not be logged.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub wifi_complete: bool,
    pub wifi_mode: u8,
    /// 255 means DHCP, otherwise static IPv4 prefix.
    pub prefix: u8,
    pub ip: [u8; 4],
    pub gateway: [u8; 4],
    pub ssid: String,
    pub password: String,
    pub ap_ssid: String,
    pub ap_password: String,
    pub mqtt_complete: bool,
    pub mqtt_network: u8,
    pub mqtt_port: u16,
    pub mqtt_keep_alive: u32,
    pub mqtt_slots: u8,
    pub broker: String,
    pub client_id: String,
    pub user: String,
    pub mqtt_password: String,
}
const MAX_TEXT: [usize; 8] = [32, 64, 32, 64, 64, 64, 64, 64];

impl Config {
    fn texts(&self) -> [&str; 8] {
        [
            &self.ssid,
            &self.password,
            &self.ap_ssid,
            &self.ap_password,
            &self.broker,
            &self.client_id,
            &self.user,
            &self.mqtt_password,
        ]
    }
    fn valid(&self) -> bool {
        self.wifi_mode <= 3
            && (self.prefix <= 32 || self.prefix == 255)
            && self.mqtt_network <= 1
            && (!self.mqtt_complete || (self.mqtt_port != 0 && (1..=16).contains(&self.mqtt_slots)))
            && self
                .texts()
                .iter()
                .zip(MAX_TEXT)
                .all(|(s, n)| s.len() <= n && !s.as_bytes().contains(&0))
    }
    pub fn encode(&self) -> Option<Vec<u8>> {
        if !self.valid() {
            return None;
        }
        let mut b = Vec::new();
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&VERSION.to_le_bytes());
        b.extend_from_slice(&[0, 0]); // total length, including CRC
        b.extend_from_slice(&[
            u8::from(self.wifi_complete) | (u8::from(self.mqtt_complete) << 1),
            self.wifi_mode,
            self.prefix,
            self.mqtt_network,
            self.mqtt_slots,
            0,
        ]);
        b.extend_from_slice(&self.mqtt_port.to_le_bytes());
        b.extend_from_slice(&self.mqtt_keep_alive.to_le_bytes());
        b.extend_from_slice(&self.ip);
        b.extend_from_slice(&self.gateway);
        for s in self.texts() {
            b.push(s.len() as u8);
            b.extend_from_slice(s.as_bytes());
        }
        let total = b.len().checked_add(4)?;
        if total > MAX_BLOB {
            return None;
        }
        b[6..8].copy_from_slice(&(total as u16).to_le_bytes());
        let crc = crate::storage::crc32(&b);
        b.extend_from_slice(&crc.to_le_bytes());
        Some(b)
    }
    pub fn decode(b: &[u8]) -> Option<Self> {
        if !(40..=MAX_BLOB).contains(&b.len())
            || b.get(..4)? != MAGIC
            || u16::from_le_bytes(b[4..6].try_into().ok()?) != VERSION
            || usize::from(u16::from_le_bytes(b[6..8].try_into().ok()?)) != b.len()
        {
            return None;
        }
        let end = b.len() - 4;
        if crate::storage::crc32(&b[..end]) != u32::from_le_bytes(b[end..].try_into().ok()?)
            || b[8] & !3 != 0
            || b[13] != 0
        {
            return None;
        }
        let mut at = 28;
        let mut read = |max: usize| -> Option<String> {
            let n = usize::from(*b.get(at)?);
            at += 1;
            if n > max || at.checked_add(n)? > end {
                return None;
            }
            let s = core::str::from_utf8(b.get(at..at + n)?).ok()?;
            at += n;
            Some(String::from(s))
        };
        let c = Self {
            wifi_complete: b[8] & 1 != 0,
            mqtt_complete: b[8] & 2 != 0,
            wifi_mode: b[9],
            prefix: b[10],
            mqtt_network: b[11],
            mqtt_slots: b[12],
            mqtt_port: u16::from_le_bytes(b[14..16].try_into().ok()?),
            mqtt_keep_alive: u32::from_le_bytes(b[16..20].try_into().ok()?),
            ip: b[20..24].try_into().ok()?,
            gateway: b[24..28].try_into().ok()?,
            ssid: read(32)?,
            password: read(64)?,
            ap_ssid: read(32)?,
            ap_password: read(64)?,
            broker: read(64)?,
            client_id: read(64)?,
            user: read(64)?,
            mqtt_password: read(64)?,
        };
        (at == end && c.valid()).then_some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Config {
        Config {
            wifi_complete: true,
            wifi_mode: 1,
            prefix: 24,
            ip: [192, 0, 2, 2],
            gateway: [192, 0, 2, 1],
            mqtt_complete: true,
            mqtt_network: 0,
            mqtt_port: 1883,
            mqtt_keep_alive: 60,
            mqtt_slots: 4,
            ssid: "TEST".into(),
            password: "example-only".into(),
            broker: "broker.invalid".into(),
            client_id: "device-test".into(),
            user: "test-user".into(),
            mqtt_password: "placeholder".into(),
            ..Default::default()
        }
    }
    #[test]
    fn roundtrip_and_corruption() {
        let c = sample();
        let b = c.encode().unwrap();
        assert!(Config::decode(&b) == Some(c));
        for n in 0..b.len() {
            assert!(Config::decode(&b[..n]).is_none());
        }
        for n in 0..b.len() {
            let mut x = b.clone();
            x[n] ^= 1;
            assert!(Config::decode(&x).is_none());
        }
    }
    #[test]
    fn bounds_and_nul() {
        let mut c = sample();
        c.ssid = "a".repeat(33);
        assert!(c.encode().is_none());
        c.ssid = "x\0y".into();
        assert!(c.encode().is_none());
        c.ssid = "x".into();
        c.mqtt_port = 0;
        assert!(c.encode().is_none());
    }
    #[test]
    fn rejects_bad_fields_with_recomputed_crc() {
        let b = sample().encode().unwrap();
        for (at, value) in [
            (4, 2),
            (8, 0x80),
            (13, 1),
            (9, 4),
            (10, 33),
            (12, 0),
            (28, 33),
            (29, 0xff),
            (29, 0),
        ] {
            let mut x = b.clone();
            x[at] = value;
            let end = x.len() - 4;
            let crc = crate::storage::crc32(&x[..end]);
            x[end..].copy_from_slice(&crc.to_le_bytes());
            assert!(Config::decode(&x).is_none());
        }
    }
    #[test]
    fn golden_vector() {
        let b = sample().encode().unwrap();
        assert_eq!(
            b.as_slice(),
            include_bytes!("recovery_config_golden.fixture")
        );
    }
}
