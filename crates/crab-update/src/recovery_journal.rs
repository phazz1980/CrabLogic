//! Device-independent redundant journal storage for transient OTA.
//!
//! The trusted atomic anchor is the commit point, NOT a flash commit marker.
//! The inactive record is erased, written and read back before anchor CAS;
//! a power cut before the CAS leaves the previous record authoritative.
//! A corrupted/missing anchored record is a hard failure (never an implicit
//! rollback). CRC protects against accidental corruption, not an attacker.
//! The platform must provide a separately protected atomic anchor, including
//! a trusted provisioned-empty state; restoring all flash and the anchor
//! together cannot be detected by this module.
use crate::recovery::{Backup, Evidence, Journal, Phase, Plan, Proof, Transaction};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const RECORD_BYTES: usize = 4096;
pub const PROGRAM_BYTES: usize = 256;
const HEADER_BYTES: usize = 40;
const CRC_BYTES: usize = 4;
const MAX_PAYLOAD_BYTES: usize = 2048;
const MAGIC: &[u8; 4] = b"CRJ1";
const SCHEMA: u16 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordSlot {
    A,
    B,
}
impl RecordSlot {
    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

/// Independently protected trusted commit record. A missing/unprovisioned or
/// corrupt anchor MUST be a backend error, never Empty. Empty means the
/// trusted provisioned generation floor is zero, not "NVS key not found".
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anchor {
    Empty,
    Committed {
        slot: RecordSlot,
        generation: u64,
        revision: u32,
        sha256: [u8; 32],
    },
}

/// Exclusive backend contract:
/// * Two erase-independent 4096-byte flash sectors (or equivalent emulation),
///   neither overlapping app/data/config nor the trusted anchor.
/// * Erase/program may fail after partially changing bytes. Completed calls
///   must be durable and synchronously read-back visible, not RAM-cache only.
///   Program offsets and sizes are 256-byte aligned. Adapter must enforce
///   actual region size, write alignment and nonoverlap.
/// * Anchor loads/CAS are durable and atomic wrt reset; errors can mean the
///   CAS did commit, so next invocation must reload. Do not initialize a
///   missing anchor remotely. Anchor compare includes digest and revision,
///   not generation alone. Enforce monotonicity on platform as defense in
///   depth. Anchor needs independent protection against rollback/tampering.
/// * Entire Store operation (including record erase/program/readback) must
///   run under an exclusive platform lock. Anchor CAS alone cannot prevent
///   concurrent writers from erasing or modifying the same inactive sector.
///   No production adapter is supplied by this crate.
pub trait DeviceStorage {
    type Error;
    fn read(&mut self, slot: RecordSlot, offset: usize, out: &mut [u8]) -> Result<(), Self::Error>;
    fn erase(&mut self, slot: RecordSlot) -> Result<(), Self::Error>;
    fn program(&mut self, slot: RecordSlot, offset: usize, data: &[u8]) -> Result<(), Self::Error>;
    fn anchor(&mut self) -> Result<Anchor, Self::Error>;
    fn compare_anchor(&mut self, expected: Anchor, next: Anchor) -> Result<bool, Self::Error>;
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error<E> {
    #[error("durable storage operation failed")]
    Storage(E),
    #[error("anchored record is missing, corrupt or inconsistent")]
    Integrity,
    #[error("stale revision or concurrent transaction")]
    Conflict,
    #[error("new transaction or transition rejected by recovery state machine")]
    Transition,
    #[error("journal payload cannot be encoded within its fixed record")]
    Format,
}

pub struct Store<B> {
    backend: B,
}
impl<B: DeviceStorage> Store<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }
    pub fn into_inner(self) -> B {
        self.backend
    }

    fn read_slot(&mut self, slot: RecordSlot) -> Result<Vec<u8>, Error<B::Error>> {
        let mut bytes = vec![0; RECORD_BYTES];
        // Small, aligned operations are convenient for MCU drivers; no
        // assumption that the hardware supports a single large read.
        for offset in (0..RECORD_BYTES).step_by(PROGRAM_BYTES) {
            self.backend
                .read(slot, offset, &mut bytes[offset..offset + PROGRAM_BYTES])
                .map_err(Error::Storage)?;
        }
        Ok(bytes)
    }

    fn current(&mut self) -> Result<(Anchor, Option<Journal>), Error<B::Error>> {
        let anchor = self.backend.anchor().map_err(Error::Storage)?;
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = anchor
        else {
            // Unanchored records can be left by interrupted first write.
            // A *trusted provisioned* Empty anchor never authorizes them.
            return Ok((anchor, None));
        };
        let bytes = self.read_slot(slot)?;
        let actual: [u8; 32] = Sha256::digest(&bytes).into();
        if actual != sha256 || generation == 0 {
            return Err(Error::Integrity);
        }
        let journal = decode_record(&bytes).ok_or(Error::Integrity)?;
        if journal.tx().generation != generation || journal.revision() != revision {
            return Err(Error::Integrity);
        }
        Ok((anchor, Some(journal)))
    }

    /// Reload the only authoritative journal; never select the newest
    /// merely by scanning flash headers or silently fall back to older data.
    pub fn load(&mut self) -> Result<Option<Journal>, Error<B::Error>> {
        self.current().map(|(_, record)| record)
    }

    /// Discover only the *immediate* exact inactive successor. This is
    /// merely a candidate for an online Current request; it grants no mount,
    /// writes or permission to fall back offline. Missing/torn candidate is
    /// not proof that the authority did not advance. Caller must obtain fresh
    /// authenticated Current for the actual authoritative record on recovery.
    pub fn reconciliation_candidate(
        &mut self,
        plan: &Plan,
    ) -> Result<Option<(Anchor, Journal)>, Error<B::Error>> {
        let (old_anchor, old) = self.current()?;
        let (Anchor::Committed { slot, .. }, Some(old)) = (old_anchor, old) else {
            return Err(Error::Integrity);
        };
        let slot = slot.other();
        let bytes = self.read_slot(slot)?;
        let Some(next) = decode_record(&bytes) else {
            return Ok(None);
        };
        let same_generation = next.tx() == old.tx()
            && old.revision().checked_add(1) == Some(next.revision())
            && next.binding() == old.binding()
            && next.backup() == old.backup();
        let new_generation = old.phase() == Phase::Complete
            && old.tx().generation.checked_add(1) == Some(next.tx().generation)
            && next.tx().id != old.tx().id
            && next.phase() == Phase::Prepared
            && next.revision() == 0
            && next.binding() != old.binding();
        if !(same_generation || new_generation) || !next.matches(plan) {
            return Ok(None);
        }
        let actual: [u8; 32] = Sha256::digest(&bytes).into();
        if record_digest(&next) != Some(actual) {
            return Err(Error::Integrity);
        }
        Ok(Some((
            Anchor::Committed {
                slot,
                generation: next.tx().generation,
                revision: next.revision(),
                sha256: actual,
            },
            next,
        )))
    }

    /// Publish only an independently signed fresh Current for the exact
    /// physically re-read inactive successor. No erase/program or operation
    /// grant is performed. The caller must hold the exclusive storage lock,
    /// supply actual live boot identity and a freshly generated local nonce,
    /// preflight the signed plan and re-check physical role before use.
    /// An error is an unknown CAS outcome: reload before retry, never roll back.
    #[allow(clippy::too_many_arguments)]
    pub fn reconcile_successor(
        &mut self,
        plan: &Plan,
        expected: Anchor,
        candidate: Anchor,
        authority: &crate::lease_receipt::VerifyingKey,
        live_boot: u64,
        nonce: [u8; 32],
        grant: &[u8],
    ) -> Result<Journal, Error<B::Error>> {
        if self.backend.anchor().map_err(Error::Storage)? != expected {
            return Err(Error::Conflict);
        }
        let (actual, next) = self
            .reconciliation_candidate(plan)?
            .ok_or(Error::Integrity)?;
        if actual != candidate {
            return Err(Error::Conflict);
        }
        crate::lease_receipt::verify_fresh(grant, authority, plan, &next, actual, live_boot, nonce)
            .map_err(|_| Error::Transition)?;
        if !self
            .backend
            .compare_anchor(expected, actual)
            .map_err(Error::Storage)?
        {
            return Err(Error::Conflict);
        }
        let (committed, record) = self.current()?;
        if committed != actual || record.as_ref() != Some(&next) {
            return Err(Error::Integrity);
        }
        Ok(next)
    }

    /// Start only if no active transaction. Starting a new generation
    /// requires the current anchored record to be Complete/Aborted.
    /// Caller independently verifies fresh trusted device inventory/rights,
    /// quiesce policy and exact preflight; this Store only persists intent.
    pub fn begin(
        &mut self,
        plan: &Plan,
        tx: Transaction,
        backup: Backup,
    ) -> Result<Journal, Error<B::Error>> {
        let (expected, previous) = self.current()?;
        let floor = match previous {
            None => 0,
            Some(j) if matches!(j.phase(), Phase::Complete | Phase::Aborted) => j.tx().generation,
            Some(_) => return Err(Error::Conflict),
        };
        let next = Journal::begin(plan, tx, floor, backup).map_err(|_| Error::Transition)?;
        self.persist(expected, &next)?;
        Ok(next)
    }

    /// Compare the full expected journal, compute the next legal transition
    /// using authenticated evidence and persist atomically. No caller-supplied
    /// arbitrary successor can bypass Journal::next. Evidence must originate
    /// from authenticated live device/backend, not an untrusted request.
    pub fn advance(
        &mut self,
        expected: &Journal,
        plan: &Plan,
        proof: Proof<Evidence>,
    ) -> Result<Journal, Error<B::Error>> {
        let (anchor, current) = self.current()?;
        if current.as_ref() != Some(expected) {
            return Err(Error::Conflict);
        }
        let next = expected.next(plan, proof).map_err(|_| Error::Transition)?;
        self.persist(anchor, &next)?;
        Ok(next)
    }

    fn persist(&mut self, expected: Anchor, next: &Journal) -> Result<(), Error<B::Error>> {
        let (bytes, used) = encode_record(next).ok_or(Error::Format)?;
        let slot = match expected {
            Anchor::Empty => RecordSlot::A,
            Anchor::Committed { slot, .. } => slot.other(),
        };
        self.backend.erase(slot).map_err(Error::Storage)?;
        // Detect a driver which reports successful erase with residual bits.
        if self.read_slot(slot)?.iter().any(|b| *b != 0xff) {
            return Err(Error::Integrity);
        }
        for offset in (0..used).step_by(PROGRAM_BYTES) {
            self.backend
                .program(slot, offset, &bytes[offset..offset + PROGRAM_BYTES])
                .map_err(Error::Storage)?;
        }
        let actual = self.read_slot(slot)?;
        if actual != bytes || decode_record(&actual).as_ref() != Some(next) {
            return Err(Error::Integrity);
        }
        let anchor = Anchor::Committed {
            slot,
            generation: next.tx().generation,
            revision: next.revision(),
            sha256: Sha256::digest(&actual).into(),
        };
        drop(bytes);
        drop(actual);
        if !self
            .backend
            .compare_anchor(expected, anchor)
            .map_err(Error::Storage)?
        {
            return Err(Error::Conflict);
        }
        // Verify what is authoritative after successful CAS too. If this
        // read fails, report unknown outcome; next invocation reloads.
        let (committed, record) = self.current()?;
        if committed != anchor || record.as_ref() != Some(next) {
            return Err(Error::Integrity);
        }
        Ok(())
    }
}

/// Fixed record envelope (little endian):
/// magic[4], schema:u16, header_len:u16, generation:u64, revision:u32,
/// transaction_id[16], payload_len:u32, strict Journal JSON, CRC32 over header
/// and payload, erased ff padding through sector end. Anchor SHA-256 covers
/// all 4096 bytes; CRC and header metadata are checked independently.
/// Canonical digest of the complete CRJ1 sector, including erased padding.
/// Decode only the exact independently selected local record. Used by
/// the autonomous signed-receipt path: no fallback to another sector.
pub fn decode_anchored_record(bytes: &[u8; RECORD_BYTES], anchor: Anchor) -> Option<Journal> {
    let Anchor::Committed {
        generation,
        revision,
        sha256,
        ..
    } = anchor
    else {
        return None;
    };
    if <[u8; 32]>::from(Sha256::digest(bytes)) != sha256 {
        return None;
    }
    let j = decode_record(bytes)?;
    if j.tx().generation != generation
        || j.revision() != revision
        || record_digest(&j) != Some(sha256)
    {
        return None;
    }
    Some(j)
}

pub fn record_digest(journal: &Journal) -> Option<[u8; 32]> {
    encode_record(journal).map(|(bytes, _)| Sha256::digest(bytes).into())
}
/// Exact canonical inactive record for a separately authorized two-phase
/// transition. This does not publish an anchor or authorize any erase.
pub fn encode_anchored_record(journal: &Journal, anchor: Anchor) -> Option<Vec<u8>> {
    let (bytes, _) = encode_record(journal)?;
    if decode_anchored_record(bytes.as_slice().try_into().ok()?, anchor).as_ref() != Some(journal) {
        return None;
    }
    Some(bytes)
}
fn encode_record(journal: &Journal) -> Option<(Vec<u8>, usize)> {
    let payload = serde_json::to_vec(journal).ok()?;
    if payload.is_empty() || payload.len() > MAX_PAYLOAD_BYTES {
        return None;
    }
    // Reject invalid serialization instead of recording a malformed object.
    if Journal::decode(&payload).ok().as_ref() != Some(journal) {
        return None;
    }
    let end = HEADER_BYTES + payload.len();
    let used = (end + CRC_BYTES).div_ceil(PROGRAM_BYTES) * PROGRAM_BYTES;
    let mut bytes = vec![0xff; RECORD_BYTES];
    bytes[..4].copy_from_slice(MAGIC);
    bytes[4..6].copy_from_slice(&SCHEMA.to_le_bytes());
    bytes[6..8].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[8..16].copy_from_slice(&journal.tx().generation.to_le_bytes());
    bytes[16..20].copy_from_slice(&journal.revision().to_le_bytes());
    bytes[20..36].copy_from_slice(&journal.tx().id);
    bytes[36..40].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes[HEADER_BYTES..end].copy_from_slice(&payload);
    let crc = crc32fast::hash(&bytes[..end]);
    bytes[end..end + CRC_BYTES].copy_from_slice(&crc.to_le_bytes());
    Some((bytes, used))
}
fn decode_record(bytes: &[u8]) -> Option<Journal> {
    if bytes.len() != RECORD_BYTES
        || bytes.get(..4)? != MAGIC
        || u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?) != SCHEMA
        || usize::from(u16::from_le_bytes(bytes.get(6..8)?.try_into().ok()?)) != HEADER_BYTES
    {
        return None;
    }
    let size = u32::from_le_bytes(bytes.get(36..40)?.try_into().ok()?) as usize;
    if size == 0 || size > MAX_PAYLOAD_BYTES {
        return None;
    }
    let end = HEADER_BYTES + size;
    let crc = u32::from_le_bytes(bytes.get(end..end + CRC_BYTES)?.try_into().ok()?);
    if crc32fast::hash(bytes.get(..end)?) != crc
        || bytes.get(end + CRC_BYTES..)?.iter().any(|b| *b != 0xff)
    {
        return None;
    }
    let journal = Journal::decode(bytes.get(HEADER_BYTES..end)?).ok()?;
    if bytes.get(8..16)? != journal.tx().generation.to_le_bytes()
        || bytes.get(16..20)? != journal.revision().to_le_bytes()
        || bytes.get(20..36)? != journal.tx().id
    {
        return None;
    }
    Some(journal)
}
