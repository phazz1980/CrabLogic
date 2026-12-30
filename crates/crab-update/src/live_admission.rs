//! One-shot authorization before stopping a live controller. Receiving an
//! arbitrary network message, an update capability flag or a signed image
//! alone must never halt logic. The actual provider obtains a fresh signed
//! Current receipt over pinned mTLS, verifies old physical identity and
//! independently signed compact next package; only then may the normal
//! Master admission gate consume this permit and quiesce.
use crate::{
    control::{Operation, Request},
    lease_guard::{MainObservation, Target},
    lease_receipt::Error,
    local_completion::{image_identity, verify_local, LocalCheckpoint, LocalRecord, RECEIPT_BYTES},
    next_transaction::CompactOffer,
    preflight::Rights,
    recovery::{Journal, Plan, Transaction},
    recovery_journal::Anchor,
};
use p256::ecdsa::VerifyingKey;
use sha2::{Digest, Sha256};

pub struct CurrentContext<'a> {
    pub board: &'a str,
    pub journal: &'a Journal,
    pub local: &'a LocalRecord,
    pub target: Target,
    pub observation: MainObservation,
    pub actual_image_bytes: u32,
    pub recovery_header: &'a [u8],
}
#[derive(Clone, Copy)]
pub struct OfferTrust<'a> {
    pub authority: &'a VerifyingKey,
    pub device: &'a VerifyingKey,
    pub release: &'a VerifyingKey,
    pub recovery: &'a VerifyingKey,
    pub rights: Rights,
}
/// Noncloneable verified authorization. It is not a storage lease, a CAS
/// acknowledgement, or permission to write any flash. The scan must check
/// current boot+anchor immediately before consuming it and require exclusive
/// update admission, bounded quiescence, drain and revoke.
pub struct VerifiedLiveOffer {
    plan: Plan,
    transaction: Transaction,
    anchor: Anchor,
    boot: u64,
}
impl VerifiedLiveOffer {
    pub fn authorize(
        ctx: CurrentContext<'_>,
        trust: OfferTrust<'_>,
        request: Request,
        fresh_receipt: &[u8; RECEIPT_BYTES],
        offer: &CompactOffer,
    ) -> Result<Self, Error> {
        if [trust.release, trust.recovery, trust.device].contains(&trust.authority)
            || trust.release == trust.recovery
            || trust.release == trust.device
            || trust.recovery == trust.device
        {
            return Err(Error::Signature);
        }
        if request.op != Operation::Current
            || request.anchor != ctx.local.checkpoint.anchor
            || request.boot_id != ctx.local.checkpoint.boot_floor
            || request.boot_id != ctx.observation.boot_id
            || request.nonce == [0; 32]
            || request.nonce == ctx.local.receipt[148..180]
            || ctx.journal.tx().generation.checked_add(1) != Some(offer.transaction.generation)
            || offer.transaction.id == [0; 16]
            || offer.transaction.id == ctx.journal.tx().id
        {
            return Err(Error::State);
        }
        let mut expected = request.payload().map_err(|_| Error::State)?;
        expected[..8].copy_from_slice(b"TR4CMP1\0");
        if fresh_receipt[..expected.len()] != expected {
            return Err(Error::State);
        }
        // Both prior local and fresh signed receipt must describe the same
        // confirmed physical main under the same Complete and boot floor.
        verify_local(
            &ctx.local.receipt,
            trust.authority,
            ctx.board,
            ctx.journal,
            ctx.local.checkpoint,
            ctx.target,
            ctx.observation,
            ctx.actual_image_bytes,
            ctx.recovery_header,
        )?;
        let fresh = LocalCheckpoint {
            anchor: request.anchor,
            receipt_sha256: Sha256::digest(fresh_receipt).into(),
            boot_floor: request.boot_id,
        };
        verify_local(
            fresh_receipt,
            trust.authority,
            ctx.board,
            ctx.journal,
            fresh,
            ctx.target,
            ctx.observation,
            ctx.actual_image_bytes,
            ctx.recovery_header,
        )?;
        let old = image_identity(&ctx.local.receipt, trust.authority)?;
        if image_identity(fresh_receipt, trust.authority)? != old {
            return Err(Error::State);
        }
        let plan = offer
            .authorize(
                ctx.board,
                old.0,
                old.1,
                old.2,
                trust.release,
                trust.recovery,
                trust.rights,
            )
            .map_err(|_| Error::Signature)?;
        if plan.binding() == ctx.journal.binding()
            && (plan.main_image() != old.0 || plan.sequence() != old.1 || plan.security_epoch() != old.2)
        {
            return Err(Error::State);
        }
        Ok(Self {
            plan,
            transaction: offer.transaction,
            anchor: request.anchor,
            boot: request.boot_id,
        })
    }
    pub fn transaction(&self) -> Transaction {
        self.transaction
    }
    pub fn binding(&self) -> [u8; 32] {
        self.plan.binding()
    }
    pub fn consume(
        self,
        current_anchor: Anchor,
        current_boot: u64,
    ) -> Result<(Plan, Transaction), Error> {
        if current_anchor != self.anchor || current_boot != self.boot {
            return Err(Error::State);
        }
        Ok((self.plan, self.transaction))
    }
}
