//! Non-secret recovery handoff in dedicated OTA NVS. It does NOT provision
//! another trust root or duplicate private keys. Both stages independently
//! load the actual provisioned device identity and pins, and compare the
//! handoff to the authenticated journal, exact image digests and live grants.
//! CRC protects torn/corrupt local records, not an attacker with raw flash.
use crate::recovery::{Image, Journal, Phase, Plan, Transaction, RECOVERY_BYTES};
use std::io;
pub const HANDOFF_BYTES: usize = 300;
const MAGIC: &[u8; 8] = b"TR4HOF1\0";
const MIN_TIME: u64 = 1_577_836_800; // 2020-01-01
const MAX_TIME: u64 = 4_102_444_800; // 2100-01-01 (bounded conversion on target)
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid recovery handoff")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryHandoff {
    pub transaction: Transaction,
    pub binding: [u8; 32],
    pub boot_floor: u64,
    /// Clock floor from the live configured TLS session. The next boot must
    /// independently establish valid current time; this is not a time source.
    pub clock_floor: u64,
    pub old_sequence: u64,
    pub old_epoch: u32,
    pub old: Image,
    pub main: Image,
    pub recovery: Image,
    /// SHA-256 of exact saved Wi-Fi/MQTT config, never the credentials.
    pub config_sha256: [u8; 32],
    pub old_version: String,
}
fn valid_image(i: Image, max: u32) -> bool {
    i.bytes > 0 && i.bytes <= max && i.bytes & 15 == 0 && i.sha256 != [0; 32]
}
fn version(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 64
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+' | b'_'))
}
impl RecoveryHandoff {
    fn validate(&self) -> io::Result<()> {
        if self.transaction.generation == 0
            || self.transaction.id == [0; 16]
            || self.binding == [0; 32]
            || self.boot_floor == 0
            || self.boot_floor == u64::MAX
            || !(MIN_TIME..MAX_TIME).contains(&self.clock_floor)
            || self.old_sequence == 0
            || self.old_epoch == 0
            || !valid_image(self.old, 0x260000)
            || !valid_image(self.main, 0x260000)
            || !valid_image(self.recovery, RECOVERY_BYTES)
            || (self.old.sha256 == self.main.sha256 && self.old.bytes != self.main.bytes)
            || self.old.sha256 == self.recovery.sha256
            || self.main.sha256 == self.recovery.sha256
            || self.config_sha256 == [0; 32]
            || !version(&self.old_version)
        {
            return Err(invalid());
        }
        Ok(())
    }
    /// Called only against independently authorized plan and the local exact
    /// durable phase. A newer journal may resume only the same transaction.
    pub fn matches(&self, j: &Journal, p: &Plan) -> io::Result<()> {
        self.validate()?;
        if self.transaction != j.tx()
            || self.binding != j.binding()
            || self.binding != p.binding()
            || !p.matches_old_main(self.old_sequence, self.old_epoch, &self.old.sha256)
            || p.main_image() != self.main
            || p.recovery_image() != self.recovery
            || !matches!(
                j.phase(),
                Phase::Prepared
                    | Phase::BackupDurable
                    | Phase::RecoveryOwned
                    | Phase::RecoveryStaged
                    | Phase::RecoveryReady
                    | Phase::MainWriting
                    | Phase::MainStaged
                    | Phase::MainTrial
                    | Phase::MainConfirmed
                    | Phase::Handoff
                    | Phase::Restoring
                    | Phase::Complete
            )
        {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<[u8; HANDOFF_BYTES]> {
        self.validate()?;
        let mut b = [0; HANDOFF_BYTES];
        b[..8].copy_from_slice(MAGIC);
        b[8..16].copy_from_slice(&self.transaction.generation.to_le_bytes());
        b[16..32].copy_from_slice(&self.transaction.id);
        b[32..64].copy_from_slice(&self.binding);
        b[64..72].copy_from_slice(&self.boot_floor.to_le_bytes());
        b[72..80].copy_from_slice(&self.clock_floor.to_le_bytes());
        b[80..88].copy_from_slice(&self.old_sequence.to_le_bytes());
        b[88..92].copy_from_slice(&self.old_epoch.to_le_bytes());
        for (off, i) in [(92, self.old), (128, self.main), (164, self.recovery)] {
            b[off..off + 4].copy_from_slice(&i.bytes.to_le_bytes());
            b[off + 4..off + 36].copy_from_slice(&i.sha256);
        }
        b[200..232].copy_from_slice(&self.config_sha256);
        let v = self.old_version.as_bytes();
        b[232..232 + v.len()].copy_from_slice(v);
        let crc = crc32fast::hash(&b[..296]);
        b[296..].copy_from_slice(&crc.to_le_bytes());
        Ok(b)
    }
    pub fn decode(b: &[u8]) -> io::Result<Self> {
        if b.len() != HANDOFF_BYTES
            || &b[..8] != MAGIC
            || crc32fast::hash(&b[..296]) != u32::from_le_bytes(b[296..300].try_into().unwrap())
        {
            return Err(invalid());
        }
        let v = &b[232..296];
        let n = v.iter().position(|c| *c == 0).ok_or_else(invalid)?;
        if v[n..].iter().any(|c| *c != 0) {
            return Err(invalid());
        }
        let image = |at: usize| Image {
            bytes: u32::from_le_bytes(b[at..at + 4].try_into().unwrap()),
            sha256: b[at + 4..at + 36].try_into().unwrap(),
        };
        let state = Self {
            transaction: Transaction {
                generation: u64::from_le_bytes(b[8..16].try_into().unwrap()),
                id: b[16..32].try_into().unwrap(),
            },
            binding: b[32..64].try_into().unwrap(),
            boot_floor: u64::from_le_bytes(b[64..72].try_into().unwrap()),
            clock_floor: u64::from_le_bytes(b[72..80].try_into().unwrap()),
            old_sequence: u64::from_le_bytes(b[80..88].try_into().unwrap()),
            old_epoch: u32::from_le_bytes(b[88..92].try_into().unwrap()),
            old: image(92),
            main: image(128),
            recovery: image(164),
            config_sha256: b[200..232].try_into().unwrap(),
            old_version: std::str::from_utf8(&v[..n])
                .map_err(|_| invalid())?
                .to_owned(),
        };
        state.validate()?;
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> RecoveryHandoff {
        RecoveryHandoff {
            transaction: Transaction {
                generation: 3,
                id: [1; 16],
            },
            binding: [2; 32],
            boot_floor: 19,
            clock_floor: 1_800_000_000,
            old_sequence: 7,
            old_epoch: 2,
            old: Image {
                bytes: 0x240000,
                sha256: [3; 32],
            },
            main: Image {
                bytes: 0x250000,
                sha256: [4; 32],
            },
            recovery: Image {
                bytes: 0xbb000,
                sha256: [5; 32],
            },
            config_sha256: [6; 32],
            old_version: "2.5.11".into(),
        }
    }
    #[test]
    fn same_image_handoff_requires_exact_length() {
        let mut h = fixture();
        h.main = h.old;
        assert_eq!(RecoveryHandoff::decode(&h.encode().unwrap()).unwrap(),h);
        h.main.bytes += 16;
        assert!(h.encode().is_err());
        h.main = h.old;
        h.recovery = h.old;
        assert!(h.encode().is_err());
    }
    #[test]
    fn exact_nonsecret_record_and_fail_closed() {
        let s = fixture();
        let b = s.encode().unwrap();
        assert_eq!(
            &b,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../specs/modular-master-ota/transient4-production/handoff-fixture.bin"
            ))
        );
        assert_eq!(RecoveryHandoff::decode(&b).unwrap(), s);
        for i in [0, 8, 16, 32, 64, 72, 80, 88, 92, 128, 164, 200, 232, 296] {
            let mut bad = b;
            bad[i] ^= 1;
            assert!(RecoveryHandoff::decode(&bad).is_err());
        }
        for (at, value) in [
            (8, 0),
            (16, 0),
            (32, 0),
            (64, 0),
            (72, 0),
            (80, 0),
            (88, 0),
            (92, 0xff),
            (128, 0xff),
            (164, 0xff),
            (200, 0),
            (232, b' '),
            (239, b'x'),
        ] {
            let mut bad = b;
            match at {
                8 | 64 | 72 | 80 => bad[at..at + 8].fill(value),
                16 => bad[at..at + 16].fill(value),
                32 | 200 => bad[at..at + 32].fill(value),
                88 | 92 | 128 | 164 => bad[at..at + 4].fill(value),
                _ => bad[at] = value,
            }
            let crc = crc32fast::hash(&bad[..296]);
            bad[296..].copy_from_slice(&crc.to_le_bytes());
            assert!(RecoveryHandoff::decode(&bad).is_err(), "offset {at}");
        }
        assert!(RecoveryHandoff::decode(&b[..299]).is_err());
    }
}
