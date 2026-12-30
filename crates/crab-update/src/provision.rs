//! Explicit device-local provisioning for the optional transient OTA
//! provider. Dedicated ota_anchor NVS only. No eFuse, no implicit trust,
//! no network provisioning command. A trusted USB initial setup must
//! enroll independent public role pins and device credentials. The
//! physical full-flash copying threat is outside this ordinary model.
use p256::ecdsa::{SigningKey, VerifyingKey};
use std::io;
pub const MAX_PROVISION: usize = 8192;
const MAGIC: &[u8; 8] = b"TR4PRV1\0";
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid OTA provisioning")
}

/// No Debug/Clone: contains device-only private material.
pub struct Provision {
    pub board_mac: [u8; 6],
    pub port: u16,
    pub bootloader_bytes: u32,
    pub bootloader_sha256: [u8; 32],
    pub authority: [u8; 65],
    pub release: [u8; 65],
    pub recovery: [u8; 65],
    pub device_signing: [u8; 32],
    pub host: String,
    pub server_name: String,
    pub ca_pem: Vec<u8>,
    pub client_cert_pem: Vec<u8>,
    pub client_key_pem: Vec<u8>,
}
impl Drop for Provision {
    fn drop(&mut self) {
        self.device_signing.fill(0);
        self.client_key_pem.fill(0);
    }
}
fn dns(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}
fn pem(b: &[u8], prefix: &[u8]) -> bool {
    b.len() <= 4096
        && b.starts_with(prefix)
        && !b.contains(&0)
        && b.iter()
            .all(|c| c.is_ascii() && !matches!(c,0..=8|11|12|14..=31|127))
}
impl Provision {
    pub fn board_id(&self) -> String {
        let mut b = String::from("c6-");
        for n in self.board_mac {
            use std::fmt::Write;
            let _ = write!(b, "{n:02x}");
        }
        b
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.board_mac == [0; 6]
            || self.board_mac == [0xff; 6]
            || self.board_mac[0] & 1 != 0
            || self.port == 0
            || self.bootloader_bytes == 0
            || self.bootloader_bytes > 0x8000
            || self.bootloader_sha256 == [0; 32]
            || !dns(&self.host)
            || !dns(&self.server_name)
            || !pem(&self.ca_pem, b"-----BEGIN CERTIFICATE-----")
            || !pem(&self.client_cert_pem, b"-----BEGIN CERTIFICATE-----")
            || !(pem(&self.client_key_pem, b"-----BEGIN PRIVATE KEY-----")
                || pem(&self.client_key_pem, b"-----BEGIN EC PRIVATE KEY-----"))
        {
            return Err(invalid());
        }
        let authority = VerifyingKey::from_sec1_bytes(&self.authority).map_err(|_| invalid())?;
        let release = VerifyingKey::from_sec1_bytes(&self.release).map_err(|_| invalid())?;
        let recovery = VerifyingKey::from_sec1_bytes(&self.recovery).map_err(|_| invalid())?;
        let device = SigningKey::from_slice(&self.device_signing).map_err(|_| invalid())?;
        if [&release, &recovery, device.verifying_key()].contains(&&authority)
            || release == recovery
            || &release == device.verifying_key()
            || &recovery == device.verifying_key()
        {
            return Err(invalid());
        }
        Ok(())
    }
    /// Device enrollment only. Persistence is performed by approved USB
    /// provisioning; the serialized bytes are private and must never log.
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let mut b = Vec::new();
        b.extend(MAGIC);
        b.extend([0u8; 4]);
        b.extend(self.board_mac);
        b.extend(self.port.to_le_bytes());
        b.extend(self.bootloader_bytes.to_le_bytes());
        b.extend(self.bootloader_sha256);
        b.extend(self.authority);
        b.extend(self.release);
        b.extend(self.recovery);
        b.extend(self.device_signing);
        for field in [
            self.host.as_bytes(),
            self.server_name.as_bytes(),
            &self.ca_pem,
            &self.client_cert_pem,
            &self.client_key_pem,
        ] {
            b.extend((field.len() as u16).to_le_bytes());
            b.extend(field);
        }
        let total = b.len() + 4;
        if total > MAX_PROVISION {
            return Err(invalid());
        }
        b[8..12].copy_from_slice(&(total as u32).to_le_bytes());
        let crc = crc32fast::hash(&b);
        b.extend(crc.to_le_bytes());
        Ok(b)
    }
    /// Bind to the actual EFUSE factory MAC read by the caller. CRC detects
    /// corruption, not an attacker with physical access; trust starts at
    /// explicit USB enrollment. A wrong or missing blob is fail closed.
    pub fn decode(bytes: &[u8], physical_mac: [u8; 6]) -> io::Result<Self> {
        if bytes.len() < 305
            || bytes.len() > MAX_PROVISION
            || &bytes[..8] != MAGIC
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize != bytes.len()
            || crc32fast::hash(&bytes[..bytes.len() - 4])
                != u32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap())
        {
            return Err(invalid());
        }
        let mut b = &bytes[12..bytes.len() - 4];
        fn take<const N: usize>(b: &mut &[u8]) -> io::Result<[u8; N]> {
            let (head, rest) = b.split_at_checked(N).ok_or_else(invalid)?;
            *b = rest;
            Ok(head.try_into().unwrap())
        }
        fn field(b: &mut &[u8], max: usize) -> io::Result<Vec<u8>> {
            let n = u16::from_le_bytes(take::<2>(b)?) as usize;
            if n == 0 || n > max {
                return Err(invalid());
            }
            let (a, rest) = b.split_at_checked(n).ok_or_else(invalid)?;
            *b = rest;
            Ok(a.to_vec())
        }
        let board_mac = take(&mut b)?;
        if board_mac != physical_mac {
            return Err(invalid());
        }
        let port = u16::from_le_bytes(take(&mut b)?);
        let bootloader_bytes = u32::from_le_bytes(take(&mut b)?);
        let bootloader_sha256 = take(&mut b)?;
        let authority = take(&mut b)?;
        let release = take(&mut b)?;
        let recovery = take(&mut b)?;
        let device_signing = take(&mut b)?;
        let host = String::from_utf8(field(&mut b, 63)?).map_err(|_| invalid())?;
        let server_name = String::from_utf8(field(&mut b, 63)?).map_err(|_| invalid())?;
        let ca_pem = field(&mut b, 4096)?;
        let client_cert_pem = field(&mut b, 4096)?;
        let client_key_pem = field(&mut b, 4096)?;
        let p = Self {
            board_mac,
            port,
            bootloader_bytes,
            bootloader_sha256,
            authority,
            release,
            recovery,
            device_signing,
            host,
            server_name,
            ca_pem,
            client_cert_pem,
            client_key_pem,
        };
        if !b.is_empty() {
            return Err(invalid());
        }
        p.validate()?;
        Ok(p)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn point(n: u8) -> [u8; 65] {
        SigningKey::from_slice(&[n; 32])
            .unwrap()
            .verifying_key()
            .to_encoded_point(false)
            .as_bytes()
            .try_into()
            .unwrap()
    }
    fn fixture() -> Provision {
        Provision {
            board_mac: [0x02, 0x00, 0x00, 0x00, 0x00, 0x01],
            port: 4042,
            bootloader_bytes: 22368,
            bootloader_sha256: [5; 32],
            authority: point(1),
            release: point(2),
            recovery: point(3),
            device_signing: [4; 32],
            host: "192.0.2.1".into(),
            server_name: "localhost".into(),
            ca_pem: b"-----BEGIN CERTIFICATE-----\nplaceholder\n".to_vec(),
            client_cert_pem: b"-----BEGIN CERTIFICATE-----\nplaceholder\n".to_vec(),
            client_key_pem: b"-----BEGIN EC PRIVATE KEY-----\nplaceholder\n".to_vec(),
        }
    }
    #[test]
    fn codec_and_roles() {
        let p = fixture();
        let b = p.encode().unwrap();
        let decoded = Provision::decode(&b, p.board_mac).unwrap();
        assert_eq!(decoded.encode().unwrap(), b);
        assert_eq!(decoded.board_id(), "c6-020000000001");
        assert!(Provision::decode(&b, [2; 6]).is_err());
        let mut b = b;
        b[70] ^= 1;
        assert!(Provision::decode(&b, p.board_mac).is_err());
        let mut p = fixture();
        p.recovery = p.authority;
        assert!(p.encode().is_err());
        let mut p = fixture();
        p.host = "http://host".into();
        assert!(p.encode().is_err());
        let mut p = fixture();
        p.client_key_pem.resize(4097, b'x');
        assert!(p.encode().is_err());
    }
}
