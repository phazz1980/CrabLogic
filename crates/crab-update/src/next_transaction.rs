//! Device and desktop agree on the exact inactive Prepared record for the
//! next update after Complete. It binds the old authenticated Current
//! report to the new signed Plan, transaction, snapshot digest and record.
//! It does not authorize erasing any module region.
use crate::{
    archive_wire::MAX_ARCHIVE,
    recovery::{Backup, Image, Journal, Phase, Plan, Transaction},
    recovery_journal::{record_digest, Anchor, RecordSlot},
};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
#[error("invalid next transient update")]
pub struct Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NextIntent {
    pub transaction: Transaction,
    pub backup: Backup,
    pub plan_binding: [u8; 32],
    pub prepared_anchor: Anchor,
}

impl NextIntent {
    /// Old identity must come from the already verified Complete receipt
    /// and actual running image (or desktop's trusted old signed Plan).
    /// Caller prepares and reads back the inactive CRJ1 sector; only
    /// the exact descriptor is signed by device/committed by authority.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        old: &Journal,
        old_anchor: Anchor,
        old_board: &str,
        old_image: Image,
        old_sequence: u64,
        old_epoch: u32,
        next: &Plan,
        transaction: Transaction,
        backup: Backup,
    ) -> Result<(Self, Journal), Error> {
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = old_anchor
        else {
            return Err(Error);
        };
        if old.phase() != Phase::Complete
            || generation != old.tx().generation
            || revision != old.revision()
            || record_digest(old) != Some(sha256)
            || generation.checked_add(1) != Some(transaction.generation)
            || transaction.id == [0; 16]
            || transaction.id == old.tx().id
            || next.board_id() != old_board
            || next.chip() != "esp32c6"
            || !next.matches_old_main(old_sequence, old_epoch, &old_image.sha256)
            || (next.main_image().sha256 == old_image.sha256 && next.main_image() != old_image)
            || next.sequence() < old_sequence
            || next.security_epoch() < old_epoch
            || (next.sequence() == old_sequence && (next.security_epoch() != old_epoch || next.main_image() != old_image))
            || (next.binding() == old.binding() && (next.main_image() != old_image || next.sequence() != old_sequence || next.security_epoch() != old_epoch))
            || !(16..=MAX_ARCHIVE).contains(&backup.bytes)
        {
            return Err(Error);
        }
        let journal = Journal::begin(next, transaction, generation, backup).map_err(|_| Error)?;
        let prepared_anchor = Anchor::Committed {
            slot: match slot {
                RecordSlot::A => RecordSlot::B,
                RecordSlot::B => RecordSlot::A,
            },
            generation: transaction.generation,
            revision: 0,
            sha256: record_digest(&journal).ok_or(Error)?,
        };
        Ok((
            Self {
                transaction,
                backup,
                plan_binding: next.binding(),
                prepared_anchor,
            },
            journal,
        ))
    }

    pub const PROPOSAL_BYTES: usize = 140;
    /// A bounded, *untrusted* proposal carrying the live measured backup.
    /// Desktop independently derives the Prepared journal from its offered
    /// transaction and verified plan, then challenges the device and checks
    /// the second signature. This frame by itself authorizes nothing.
    pub fn proposal_bytes(self) -> Result<[u8; Self::PROPOSAL_BYTES], Error> {
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = self.prepared_anchor
        else {
            return Err(Error);
        };
        if generation == 0
            || generation != self.transaction.generation
            || revision != 0
            || self.transaction.id == [0; 16]
            || self.plan_binding == [0; 32]
            || self.backup.sha256 == [0; 32]
            || sha256 == [0; 32]
            || !(16..=MAX_ARCHIVE).contains(&self.backup.bytes)
        {
            return Err(Error);
        }
        let mut b = [0u8; Self::PROPOSAL_BYTES];
        b[..8].copy_from_slice(b"TR4NXT2\0");
        b[8..16].copy_from_slice(&generation.to_le_bytes());
        b[16..32].copy_from_slice(&self.transaction.id);
        b[32..64].copy_from_slice(&self.plan_binding);
        b[64..68].copy_from_slice(&self.backup.bytes.to_le_bytes());
        b[68..100].copy_from_slice(&self.backup.sha256);
        b[100] = match slot {
            RecordSlot::A => 1,
            RecordSlot::B => 2,
        };
        b[104..108].copy_from_slice(&revision.to_le_bytes());
        b[108..140].copy_from_slice(&sha256);
        Ok(b)
    }
    pub fn from_proposal(b: [u8; Self::PROPOSAL_BYTES]) -> Result<Self, Error> {
        if &b[..8] != b"TR4NXT2\0" || b[101..104] != [0; 3] {
            return Err(Error);
        }
        let generation = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let intent = Self {
            transaction: Transaction {
                generation,
                id: b[16..32].try_into().unwrap(),
            },
            plan_binding: b[32..64].try_into().unwrap(),
            backup: Backup {
                bytes: u32::from_le_bytes(b[64..68].try_into().unwrap()),
                sha256: b[68..100].try_into().unwrap(),
            },
            prepared_anchor: Anchor::Committed {
                slot: match b[100] {
                    1 => RecordSlot::A,
                    2 => RecordSlot::B,
                    _ => return Err(Error),
                },
                generation,
                revision: u32::from_le_bytes(b[104..108].try_into().unwrap()),
                sha256: b[108..140].try_into().unwrap(),
            },
        };
        if intent.proposal_bytes()? != b {
            return Err(Error);
        }
        Ok(intent)
    }
    pub fn write_proposal(self, stream: &mut impl std::io::Write) -> std::io::Result<()> {
        stream.write_all(&self.proposal_bytes().map_err(std::io::Error::other)?)?;
        stream.flush()
    }
    pub fn read_proposal(stream: &mut impl std::io::Read) -> std::io::Result<Self> {
        let mut b = [0; Self::PROPOSAL_BYTES];
        stream.read_exact(&mut b)?;
        Self::from_proposal(b).map_err(std::io::Error::other)
    }

    /// Canonical transcript for second device signature. The old
    /// Current report already includes fresh authority challenge; both
    /// signatures are checked independently by host. Bounded length
    /// prefix prevents ambiguous concatenation.
    pub fn signing_bytes(self, old_report: &[u8]) -> Result<Vec<u8>, Error> {
        if old_report.is_empty() || old_report.len() > 4096 {
            return Err(Error);
        }
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = self.prepared_anchor
        else {
            return Err(Error);
        };
        if generation != self.transaction.generation || revision != 0 {
            return Err(Error);
        }
        let mut b = Vec::with_capacity(old_report.len() + 160);
        b.extend_from_slice(b"TR4NEXT1");
        b.extend_from_slice(&(old_report.len() as u32).to_le_bytes());
        b.extend_from_slice(old_report);
        b.extend_from_slice(&self.transaction.generation.to_le_bytes());
        b.extend_from_slice(&self.transaction.id);
        b.extend_from_slice(&self.plan_binding);
        b.extend_from_slice(&self.backup.bytes.to_le_bytes());
        b.extend_from_slice(&self.backup.sha256);
        b.push(match slot {
            RecordSlot::A => 1,
            RecordSlot::B => 2,
        });
        b.extend_from_slice(&[0; 3]);
        b.extend_from_slice(&generation.to_le_bytes());
        b.extend_from_slice(&revision.to_le_bytes());
        b.extend_from_slice(&sha256);
        Ok(b)
    }
}

/// The exact new signed package pair and bounded base inventory. The keys
/// are provisioned independently on the MCU; the wire never supplies them.
pub struct Offer {
    pub transaction: Transaction,
    pub inventory: Vec<u8>,
    pub main: Vec<u8>,
    pub main_signature: [u8; 64],
    pub recovery: Vec<u8>,
    pub recovery_signature: [u8; 64],
}
const MAX_OFFER_FIELD: usize = 8192;
impl Offer {
    pub fn write_to(&self, w: &mut impl std::io::Write) -> std::io::Result<()> {
        w.write_all(b"TR4PLN1\0")?;
        w.write_all(&self.transaction.generation.to_le_bytes())?;
        w.write_all(&self.transaction.id)?;
        for b in [&self.inventory, &self.main, &self.recovery] {
            if b.is_empty() || b.len() > MAX_OFFER_FIELD {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            w.write_all(&(b.len() as u16).to_le_bytes())?;
            w.write_all(b)?;
        }
        w.write_all(&self.main_signature)?;
        w.write_all(&self.recovery_signature)?;
        w.flush()
    }
    pub fn read_from(r: &mut impl std::io::Read) -> std::io::Result<Self> {
        let mut h = [0; 32];
        r.read_exact(&mut h)?;
        if &h[..8] != b"TR4PLN1\0" {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let transaction = Transaction {
            generation: u64::from_le_bytes(h[8..16].try_into().unwrap()),
            id: h[16..].try_into().unwrap(),
        };
        if transaction.generation == 0 || transaction.id == [0; 16] {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        fn field(r: &mut impl std::io::Read) -> std::io::Result<Vec<u8>> {
            let mut b = [0; 2];
            r.read_exact(&mut b)?;
            let n = u16::from_le_bytes(b) as usize;
            if n == 0 || n > MAX_OFFER_FIELD {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            let mut b = vec![0; n];
            r.read_exact(&mut b)?;
            Ok(b)
        }
        let inventory = field(r)?;
        let main = field(r)?;
        let recovery = field(r)?;
        let mut main_signature = [0; 64];
        let mut recovery_signature = [0; 64];
        r.read_exact(&mut main_signature)?;
        r.read_exact(&mut recovery_signature)?;
        Ok(Self {
            transaction,
            inventory,
            main,
            main_signature,
            recovery,
            recovery_signature,
        })
    }
    pub fn authorize(
        &self,
        main_key: &p256::ecdsa::VerifyingKey,
        main_id: &str,
        recovery_key: &p256::ecdsa::VerifyingKey,
        recovery_id: &str,
        rights: crate::preflight::Rights,
    ) -> Result<Plan, Error> {
        if [&self.inventory, &self.main, &self.recovery]
            .iter()
            .any(|b| b.is_empty() || b.len() > MAX_OFFER_FIELD)
        {
            return Err(Error);
        }
        let inv: crate::preflight::Inventory =
            serde_json::from_slice(&self.inventory).map_err(|_| Error)?;
        Plan::authorize(
            &inv,
            rights,
            crate::lease_guard::Geometry::for_chip("esp32c6")
                .ok_or(Error)?
                .layout,
            crate::recovery::SignedPackage {
                manifest: &self.main,
                signature: &self.main_signature,
                key_id: main_id,
                key: main_key,
            },
            crate::recovery::SignedPackage {
                manifest: &self.recovery,
                signature: &self.recovery_signature,
                key_id: recovery_id,
                key: recovery_key,
            },
        )
        .map_err(|_| Error)
    }
}

/// Static signed release descriptors, no JSON/preflight parser on MCU.
/// Host uses full Offer/Plan and validates matching binding independently.
pub struct CompactOffer {
    pub transaction: Transaction,
    pub packages: [[u8; crate::recovery::COMPACT_SIGNED]; 2],
}
impl CompactOffer {
    pub fn write_to(&self, w: &mut impl std::io::Write) -> std::io::Result<()> {
        w.write_all(b"TR4CPN1\0")?;
        w.write_all(&self.transaction.generation.to_le_bytes())?;
        w.write_all(&self.transaction.id)?;
        for p in &self.packages {
            w.write_all(p)?;
        }
        w.flush()
    }
    pub fn read_from(r: &mut impl std::io::Read) -> std::io::Result<Self> {
        let mut h = [0; 32];
        r.read_exact(&mut h)?;
        if &h[..8] != b"TR4CPN1\0" {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let transaction = Transaction {
            generation: u64::from_le_bytes(h[8..16].try_into().unwrap()),
            id: h[16..].try_into().unwrap(),
        };
        if transaction.generation == 0 || transaction.id == [0; 16] {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut packages = [[0; crate::recovery::COMPACT_SIGNED]; 2];
        for p in &mut packages {
            r.read_exact(p)?;
        }
        Ok(Self {
            transaction,
            packages,
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn authorize(
        &self,
        board: &str,
        old: Image,
        sequence: u64,
        epoch: u32,
        mk: &p256::ecdsa::VerifyingKey,
        rk: &p256::ecdsa::VerifyingKey,
        rights: crate::preflight::Rights,
    ) -> Result<Plan, Error> {
        Plan::authorize_compact(
            board,
            old,
            sequence,
            epoch,
            rights,
            &self.packages[0],
            &self.packages[1],
            mk,
            rk,
        )
        .map_err(|_| Error)
    }
}
