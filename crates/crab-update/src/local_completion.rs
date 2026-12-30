//! Autonomous signed Complete checkpoint for ordinary controller use.
//! Deliberately separate from the protected monotonic provider: a physical
//! attacker restoring all flash and its checkpoint can replay it. Network
//! signatures, local consistency, measured boot and header guards remain
//! mandatory. No full manifests or original inventory needed at boot.
use crate::{
    lease_guard::{Geometry, Lease, MainObservation, Target},
    lease_receipt::{current_payload, Error},
    recovery::{Image, Journal, Layout, Phase, Plan},
    recovery_journal::{record_digest, Anchor, RecordSlot},
};
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use sha2::{Digest, Sha256};

pub const PAYLOAD_BYTES: usize = 260;
pub const RECEIPT_BYTES: usize = 324;
const MAGIC: &[u8; 8] = b"TR4CMP1\0";
const USB_MAGIC: &[u8; 8] = b"TR4USB1\0";

fn hash(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Host signer must authenticate fresh Current, exact Complete journal
/// and measured new main before creating this domain-separated descriptor.
pub fn payload(
    plan: &Plan,
    journal: &Journal,
    anchor: Anchor,
    boot: u64,
    nonce: [u8; 32],
) -> Result<[u8; PAYLOAD_BYTES], Error> {
    if journal.phase() != Phase::Complete || plan.chip() != "esp32c6" {
        return Err(Error::State);
    }
    let geometry = Geometry::for_chip(plan.chip()).ok_or(Error::State)?;
    if plan.layout() != geometry.layout {
        return Err(Error::State);
    }
    let current = current_payload(plan, journal, anchor, boot, nonce)?;
    let mut b = [0; PAYLOAD_BYTES];
    b[..188].copy_from_slice(&current);
    b[..8].copy_from_slice(MAGIC);
    let image = plan.main_image();
    b[188..192].copy_from_slice(&image.bytes.to_le_bytes());
    b[192..224].copy_from_slice(&image.sha256);
    b[224..232].copy_from_slice(&plan.sequence().to_le_bytes());
    b[232..236].copy_from_slice(&plan.security_epoch().to_le_bytes());
    for (i, v) in [
        geometry.layout.main_offset,
        geometry.layout.main_bytes,
        geometry.layout.recovery_offset,
        geometry.layout.recovery_bytes,
        geometry.permanent_base,
        geometry.permanent_bytes,
    ]
    .into_iter()
    .enumerate()
    {
        b[236 + i * 4..240 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    Ok(b)
}

/// Distinct domain for an offline, physical USB initial installation. The
/// receipt is written only after verified flash/geometry/module readback.
pub fn usb_enrollment_payload(
    plan: &Plan, journal: &Journal, anchor: Anchor, nonce: [u8; 32],
) -> Result<[u8; PAYLOAD_BYTES], Error> {
    if journal.tx().generation != 1 || journal.revision() != 1 || journal.boot_id() != 1
        || !plan.matches_old_main(plan.sequence(), plan.security_epoch(), &plan.main_image().sha256)
    {
        return Err(Error::State);
    }
    let mut b = payload(plan, journal, anchor, 1, nonce)?;
    b[..8].copy_from_slice(USB_MAGIC);
    Ok(b)
}

/// Atomically persist receipt together with this checkpoint in local NVS.
/// Before each autonomous boot advance/readback the local boot floor.
/// Missing/corrupt state is denial, not provisioned empty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalCheckpoint {
    pub anchor: Anchor,
    pub receipt_sha256: [u8; 32],
    pub boot_floor: u64,
}

fn signed<'a>(b: &'a [u8], key: &VerifyingKey) -> Result<&'a [u8], Error> {
    if b.len() != RECEIPT_BYTES {
        return Err(Error::State);
    }
    let sig = Signature::from_slice(&b[PAYLOAD_BYTES..]).map_err(|_| Error::Signature)?;
    key.verify(&b[..PAYLOAD_BYTES], &sig)
        .map_err(|_| Error::Signature)?;
    Ok(&b[..PAYLOAD_BYTES])
}

#[allow(clippy::too_many_arguments)]
pub fn verify_fresh_install(
    b: &[u8],
    key: &VerifyingKey,
    plan: &Plan,
    j: &Journal,
    anchor: Anchor,
    nonce: [u8; 32],
    target: Target,
    obs: MainObservation,
    actual_bytes: u32,
    header: &[u8],
) -> Result<(LocalCheckpoint, Lease), Error> {
    if plan.is_image_key(key) {
        return Err(Error::Signature);
    }
    if signed(b, key)? != payload(plan, j, anchor, obs.boot_id, nonce)? {
        return Err(Error::State);
    }
    let local = LocalCheckpoint {
        anchor,
        receipt_sha256: hash(b),
        boot_floor: obs.boot_id,
    };
    let lease = verify_local(
        b,
        key,
        plan.board_id(),
        j,
        local,
        target,
        obs,
        actual_bytes,
        header,
    )?;
    Ok((local, lease))
}

/// Local ordinary-controller trust model selected by owner. Verifies
/// a cached exact Complete descriptor against live physical observation,
/// current anchored journal and local boot floor. No server, full Plan or
/// signature renewal at boot. Cannot authenticate a new update.
#[allow(clippy::too_many_arguments)]
pub fn verify_local(
    receipt: &[u8],
    key: &VerifyingKey,
    board_id: &str,
    j: &Journal,
    local: LocalCheckpoint,
    target: Target,
    obs: MainObservation,
    actual_bytes: u32,
    header: &[u8],
) -> Result<Lease, Error> {
    if j.phase() != Phase::Complete
        || board_id.is_empty()
        || obs.boot_id != local.boot_floor
        || hash(receipt) != local.receipt_sha256
    {
        return Err(Error::State);
    }
    let b = signed(receipt, key)?;
    let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = local.anchor
    else {
        return Err(Error::State);
    };
    let slot = match slot {
        RecordSlot::A => 1,
        RecordSlot::B => 2,
    };
    let boot = u64_at(b, 140);
    let domain_ok = &b[..8] == MAGIC || (&b[..8] == USB_MAGIC
        && generation == 1 && revision == 1 && boot == 1 && j.boot_id() == 1);
    if !domain_ok
        || b[8] != 1
        || b[9] != slot
        || b[10..16] != [0; 6]
        || u64_at(b, 16) != generation
        || generation != j.tx().generation
        || u32_at(b, 24) != revision
        || revision != j.revision()
        || b[28..44] != j.tx().id
        || b[44..76] != sha256
        || record_digest(j) != Some(sha256)
        || b[76..108] != j.binding()
        || b[108..140] != hash(board_id.as_bytes())
        || boot < j.boot_id()
        || boot == 0
        || boot > local.boot_floor
        || b[148..180] == [0; 32]
        || u64_at(b, 180) != j.boot_id()
    {
        return Err(Error::State);
    }
    let image = Image {
        bytes: u32_at(b, 188),
        sha256: b[192..224].try_into().unwrap(),
    };
    let geometry = Geometry {
        layout: Layout {
            main_offset: u32_at(b, 236),
            main_bytes: u32_at(b, 240),
            recovery_offset: u32_at(b, 244),
            recovery_bytes: u32_at(b, 248),
        },
        permanent_base: u32_at(b, 252),
        permanent_bytes: u32_at(b, 256),
    };
    Lease::open_local_complete(
        j,
        geometry,
        target,
        obs,
        image,
        actual_bytes,
        u64_at(b, 224),
        u32_at(b, 232),
        header,
    )
    .map_err(Error::from)
}

/// Fixed-size atomic local NVS blob; checksum catches torn/corrupt local
/// metadata. Signature is verified separately against pinned authority.
pub const LOCAL_BYTES: usize = 420;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRecord {
    pub checkpoint: LocalCheckpoint,
    pub receipt: [u8; RECEIPT_BYTES],
}
impl LocalRecord {
    pub fn encode(&self) -> Result<[u8; LOCAL_BYTES], Error> {
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = self.checkpoint.anchor
        else {
            return Err(Error::State);
        };
        if generation == 0
            || self.checkpoint.boot_floor == 0
            || hash(&self.receipt) != self.checkpoint.receipt_sha256
        {
            return Err(Error::State);
        }
        let mut b = [0; LOCAL_BYTES];
        b[..8].copy_from_slice(b"TR4LOC1\0");
        b[8] = match slot {
            RecordSlot::A => 1,
            RecordSlot::B => 2,
        };
        b[12..20].copy_from_slice(&generation.to_le_bytes());
        b[20..24].copy_from_slice(&revision.to_le_bytes());
        b[24..56].copy_from_slice(&sha256);
        b[56..64].copy_from_slice(&self.checkpoint.boot_floor.to_le_bytes());
        b[64..388].copy_from_slice(&self.receipt);
        let sum = hash(&b[..388]);
        b[388..].copy_from_slice(&sum);
        Ok(b)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        if b.len() != LOCAL_BYTES
            || &b[..8] != b"TR4LOC1\0"
            || b[9..12] != [0; 3]
            || b[388..] != hash(&b[..388])
        {
            return Err(Error::State);
        }
        let slot = match b[8] {
            1 => RecordSlot::A,
            2 => RecordSlot::B,
            _ => return Err(Error::State),
        };
        let receipt: [u8; RECEIPT_BYTES] = b[64..388].try_into().unwrap();
        let checkpoint = LocalCheckpoint {
            anchor: Anchor::Committed {
                slot,
                generation: u64_at(b, 12),
                revision: u32_at(b, 20),
                sha256: b[24..56].try_into().unwrap(),
            },
            receipt_sha256: hash(&receipt),
            boot_floor: u64_at(b, 56),
        };
        let r = Self {
            checkpoint,
            receipt,
        };
        if r.encode()?.as_slice() != b {
            return Err(Error::State);
        }
        Ok(r)
    }
    /// Candidate next boot. Must be durably committed/read back only after
    /// signature and actual main/header checks, before exposing storage.
    pub fn next_boot(&self) -> Result<Self, Error> {
        let mut next = self.clone();
        next.checkpoint.boot_floor = next
            .checkpoint
            .boot_floor
            .checked_add(1)
            .ok_or(Error::State)?;
        Ok(next)
    }
}

/// Signed measured image descriptor, bounded before a device hashes flash.
pub fn image_identity(receipt: &[u8], key: &VerifyingKey) -> Result<(Image, u64, u32), Error> {
    let b = signed(receipt, key)?;
    let bytes = u32_at(b, 188);
    if (&b[..8] != MAGIC && !(&b[..8] == USB_MAGIC
        && u64_at(b, 16) == 1 && u32_at(b, 24) == 1 && u64_at(b, 140) == 1))
        || bytes == 0 || bytes > 0x260000 {
        return Err(Error::State);
    }
    Ok((
        Image {
            bytes,
            sha256: b[192..224].try_into().unwrap(),
        },
        u64_at(b, 224),
        u32_at(b, 232),
    ))
}
