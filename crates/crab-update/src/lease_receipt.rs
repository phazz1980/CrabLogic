//! Verification of the authority's existing TR4GRT1 Current grant at the
//! main runtime boundary. A cached Complete grant is NOT a fresh Current.
//! An offline mount additionally requires a separately protected current
//! anchor, digest of that exact previously authenticated grant and a
//! monotonic boot floor. Mere NVS/CRC/host-supplied flags are not sufficient.
//! This module neither provisions that protected store nor authorizes
//! flash writes; platform boot/measurement and lock evidence are required
//! by Lease::open, and the platform must revoke access before any OTA.
use crate::{
    lease_guard::{self, Lease, MainObservation, Target},
    recovery::{Journal, Phase, Plan, Transaction},
    recovery_journal::{record_digest, Anchor, RecordSlot},
};
pub use p256::ecdsa::VerifyingKey;
use p256::ecdsa::{signature::Verifier, Signature};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const PAYLOAD_BYTES: usize = 188;
pub const GRANT_BYTES: usize = 252;
const MAGIC: &[u8; 8] = b"TR4GRT1\0";
const CURRENT: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum Error {
    #[error("invalid, stale or mismatched Current receipt")]
    State,
    #[error("Current receipt signature or authority key is invalid")]
    Signature,
    #[error("lease rejected by physical/boot guard")]
    Lease(#[from] lease_guard::Error),
}

/// Verified in RAM for one current boot. Private fields prevent fabricating
/// receipt evidence from wire assertions or passing an old boot as current.
pub struct CurrentProof {
    anchor: Anchor,
    binding: [u8; 32],
    tx: Transaction,
    phase: Phase,
    live_boot: u64,
    grant_digest: [u8; 32],
    fresh: bool,
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Canonical unsigned Current request payload. This is a challenge-bound
/// request, not evidence that the remote authority has granted permission.
pub fn current_payload(
    plan: &Plan,
    journal: &Journal,
    trusted_anchor: Anchor,
    grant_boot: u64,
    nonce: [u8; 32],
) -> Result<[u8; PAYLOAD_BYTES], Error> {
    let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = trusted_anchor
    else {
        return Err(Error::State);
    };
    if !journal.matches(plan)
        || generation != journal.tx().generation
        || revision != journal.revision()
        || Some(sha256) != record_digest(journal)
        || grant_boot == 0
        || grant_boot < journal.boot_id()
        || nonce == [0; 32]
    {
        return Err(Error::State);
    }
    let mut payload = [0; PAYLOAD_BYTES];
    payload[..8].copy_from_slice(MAGIC);
    payload[8] = CURRENT;
    payload[9] = match slot {
        RecordSlot::A => 1,
        RecordSlot::B => 2,
    };
    payload[16..24].copy_from_slice(&generation.to_le_bytes());
    payload[24..28].copy_from_slice(&revision.to_le_bytes());
    payload[28..44].copy_from_slice(&journal.tx().id);
    payload[44..76].copy_from_slice(&sha256);
    payload[76..108].copy_from_slice(&plan.binding());
    payload[108..140].copy_from_slice(&digest(plan.board_id().as_bytes()));
    payload[140..148].copy_from_slice(&grant_boot.to_le_bytes());
    payload[148..180].copy_from_slice(&nonce);
    payload[180..188].copy_from_slice(&journal.boot_id().to_le_bytes());
    Ok(payload)
}

/// Online response to this boot's freshly generated nonce. The anchor
/// must be obtained independently (or reconciling an authenticated
/// successor), and the key must be pinned, not downloaded alongside the
/// receipt. The authority must have committed the nonce before signing.
pub fn verify_fresh(
    bytes: &[u8],
    key: &VerifyingKey,
    plan: &Plan,
    journal: &Journal,
    trusted_anchor: Anchor,
    live_boot: u64,
    nonce: [u8; 32],
) -> Result<CurrentProof, Error> {
    let expected = current_payload(plan, journal, trusted_anchor, live_boot, nonce)?;
    verify_exact(
        bytes,
        key,
        plan,
        journal,
        trusted_anchor,
        expected,
        live_boot,
        true,
    )
}

/// An offline completion checkpoint may only be saved *atomically* after
/// fresh Current, durable Complete and actual device lease guard success.
/// The caller reads it from a separately protected monotonic provider.
/// If that provider is absent (including unprovisioned/missing NVS), it
/// must refuse to call this verifier. Restoring flash and its floor together
/// is out of scope unless hardware/provider prevents that rollback.
pub struct ProtectedCompletion {
    pub anchor: Anchor,
    pub grant_digest: [u8; 32],
    /// Latest protected boot floor, >= the receipt's boot. This must be
    /// monotonically advanced at each boot before granting storage.
    pub boot_floor: u64,
}

/// Offline reuse only for the exact anchored Complete journal and exact
/// cached grant. No in-progress or abort fallback. No authority mutation
/// or future-boot Current can be obtained from this proof.
pub fn verify_completed_offline(
    bytes: &[u8],
    key: &VerifyingKey,
    plan: &Plan,
    journal: &Journal,
    protected: ProtectedCompletion,
    live_boot: u64,
) -> Result<CurrentProof, Error> {
    if bytes.len() != GRANT_BYTES
        || journal.phase() != Phase::Complete
        || digest(bytes) != protected.grant_digest
        || live_boot != protected.boot_floor
    {
        return Err(Error::State);
    }
    let grant_boot = u64::from_le_bytes(bytes[140..148].try_into().map_err(|_| Error::State)?);
    let nonce = bytes[148..180].try_into().map_err(|_| Error::State)?;
    if grant_boot > protected.boot_floor {
        return Err(Error::State);
    }
    let expected = current_payload(plan, journal, protected.anchor, grant_boot, nonce)?;
    verify_exact(
        bytes,
        key,
        plan,
        journal,
        protected.anchor,
        expected,
        live_boot,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn verify_exact(
    bytes: &[u8],
    key: &VerifyingKey,
    plan: &Plan,
    journal: &Journal,
    anchor: Anchor,
    expected: [u8; PAYLOAD_BYTES],
    live_boot: u64,
    fresh: bool,
) -> Result<CurrentProof, Error> {
    if bytes.len() != GRANT_BYTES || bytes[..PAYLOAD_BYTES] != expected {
        return Err(Error::State);
    }
    if plan.is_image_key(key) {
        return Err(Error::Signature);
    }
    let signature = Signature::from_slice(&bytes[PAYLOAD_BYTES..]).map_err(|_| Error::Signature)?;
    key.verify(&expected, &signature)
        .map_err(|_| Error::Signature)?;
    Ok(CurrentProof {
        anchor,
        binding: plan.binding(),
        tx: journal.tx(),
        phase: journal.phase(),
        live_boot,
        grant_digest: digest(bytes),
        fresh,
    })
}

/// Created only after the current grant and all physical lease guards have
/// been checked. The completion digest is not exposed by an unmounted
/// CurrentProof or by an offline proof.
pub struct AuthorizedLease {
    lease: Lease,
    fresh_completion: Option<[u8; 32]>,
}
impl AuthorizedLease {
    pub fn completion_digest(&self) -> Option<[u8; 32]> {
        self.fresh_completion
    }
    pub fn into_lease(self) -> Lease {
        self.lease
    }
}

impl CurrentProof {
    /// Recheck proof against the live protected anchor and measured current
    /// boot, including exact header guard, before giving the extent API its
    /// lease. The caller must hold exclusive runtime ownership and revoke
    /// all mappings before committing a new journal or switching owner.
    pub fn open_lease(
        &self,
        anchor: Anchor,
        plan: &Plan,
        journal: &Journal,
        target: Target,
        observation: MainObservation,
        header: &[u8],
    ) -> Result<AuthorizedLease, Error> {
        if !matches!(
            journal.phase(),
            Phase::Prepared | Phase::Restoring | Phase::Complete
        ) || (journal.phase() == Phase::Prepared && !self.fresh)
            || self.anchor != anchor
            || self.binding != plan.binding()
            || self.tx != journal.tx()
            || self.phase != journal.phase()
            || self.live_boot != observation.boot_id
        {
            return Err(Error::State);
        }
        // Recompute the canonical journal digest: matching generation and
        // revision alone is insufficient.
        let Anchor::Committed {
            generation,
            revision,
            sha256,
            ..
        } = anchor
        else {
            return Err(Error::State);
        };
        if generation != journal.tx().generation
            || revision != journal.revision()
            || Some(sha256) != record_digest(journal)
        {
            return Err(Error::State);
        }
        let lease = Lease::open(journal, plan, target, observation, header)?;
        Ok(AuthorizedLease {
            lease,
            fresh_completion: (self.phase == Phase::Complete && self.fresh)
                .then_some(self.grant_digest),
        })
    }
}
