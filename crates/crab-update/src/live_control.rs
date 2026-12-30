//! Device side of the authenticated **live** Current/Next negotiation.
//! No storage mutation, network startup, or scan stop occurs here. The board
//! transport supplies pinned mTLS and entropy; the same Next stream remains
//! owned by the management worker until the real scan returns quiescence.
use crate::preflight::Rights;
use crate::{
    archive_wire::ArchiveStream,
    control::{self, wire, AuthenticatedDevice, DeviceSigningKey, Operation, Purpose, Request},
    live_admission::{CurrentContext, OfferTrust, VerifiedLiveOffer},
    local_completion::{image_identity, verify_local, LocalCheckpoint, RECEIPT_BYTES},
    next_transaction::{CompactOffer, NextIntent},
    recovery::Image,
};
use p256::ecdsa::VerifyingKey;
use sha2::{Digest, Sha256};
use std::io;

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "live OTA negotiation denied",
    )
}

/// The verified permit is transferred to the scan exactly once; the worker
/// retains the session, exact signed offer and request for the post-drain
/// proposal. None of these is a flash lease or an authority CAS ACK.
pub struct PendingLive<S> {
    pub permit: VerifiedLiveOffer,
    pub session: NextSession<S>,
}
pub struct NextSession<S> {
    stream: S,
    request: Request,
    offer: CompactOffer,
    plan_binding: [u8; 32],
    image: Image,
    authority: VerifyingKey,
    device: VerifyingKey,
    rights: Rights,
}
impl<S: ArchiveStream> NextSession<S> {
    pub fn offer(&self) -> &CompactOffer {
        &self.offer
    }
    pub fn request(&self) -> Request {
        self.request
    }
    /// Call ONLY after actual maintenance/quiesce, exclusive storage ownership,
    /// snapshot measurement, durable offer and inactive journal readback.
    /// A valid ACK permits local mirror publication of that precise record,
    /// not any destructive writes. An ambiguous response needs reconciliation.
    #[inline(never)]
    pub fn commit_prepared(
        mut self,
        intent: NextIntent,
        signer: &DeviceSigningKey,
    ) -> io::Result<()> {
        if signer.verifying_key() != &self.device
            || intent.transaction != self.offer.transaction
            || intent.plan_binding != self.plan_binding
        {
            return Err(denied());
        }
        intent.write_proposal(&mut self.stream)?;
        let mut report = report(self.request, self.image, self.rights, true);
        let (challenge, wants_next) = wire::read_challenge(&mut self.stream)?;
        if !wants_next || challenge == [0; 32] {
            return Err(denied());
        }
        control::sign_report(&mut report, challenge, signer)?;
        let second = control::sign_next(&report, challenge, intent, signer)?;
        wire::send_report(&mut self.stream, &report, challenge, Some(second))?;
        self.stream.finish_write()?;
        let ack = wire::read_result(&mut self.stream, control::COMMIT_BYTES)?;
        control::verify_commit(&ack, &self.authority, self.request, intent.prepared_anchor)
    }
}
/// The caller has independently verified the old signed Current, the
/// exact persisted offer, and the measured inactive Prepared record. Reuse
/// the same challenge-bound commit protocol, never mint a replacement offer.
#[allow(clippy::too_many_arguments)]
pub fn commit_exact_retry<S: ArchiveStream>(
    stream: S,
    request: Request,
    offer: CompactOffer,
    intent: NextIntent,
    image: Image,
    authority: &VerifyingKey,
    device: &DeviceSigningKey,
    rights: Rights,
) -> io::Result<()> {
    NextSession {
        stream,
        request,
        offer,
        plan_binding: intent.plan_binding,
        image,
        authority: *authority,
        device: *device.verifying_key(),
        rights,
    }
    .commit_prepared(intent, device)
}
fn report(
    request: Request,
    image: Image,
    rights: Rights,
    maintenance: bool,
) -> AuthenticatedDevice {
    use crate::preflight::Slot;
    AuthenticatedDevice {
        request,
        device_key_hash: [0; 32],
        signature: [0; 64],
        image,
        running: Slot::A,
        selected: Slot::A,
        confirmed: true,
        maintenance,
        rights,
        prepared: None,
    }
}

/// Performs two bounded TLS exchanges while the user's logic is running.
/// The first receives a read-only signed Current. The second gets the
/// immutable signed offer only, BEFORE asking the scan to quiesce. Distinct
/// fresh nonces bind both requests to the measured boot and exact anchor.
/// `connect` must use the provisioned, authenticated endpoint (no plain TCP).
pub fn negotiate<S: ArchiveStream>(
    ctx: CurrentContext<'_>,
    trust: OfferTrust<'_>,
    signer: &DeviceSigningKey,
    current_nonce: [u8; 32],
    next_nonce: [u8; 32],
    mut connect: impl FnMut() -> io::Result<S>,
) -> io::Result<PendingLive<S>> {
    if signer.verifying_key() != trust.device
        || !trust.rights.authenticated
        || !trust.rights.core
        || !trust.rights.components
        || ctx.target.outputs_inhibited
        || current_nonce == next_nonce
        || current_nonce == [0; 32]
        || next_nonce == [0; 32]
        || current_nonce == ctx.local.receipt[148..180]
        || next_nonce == ctx.local.receipt[148..180]
    {
        return Err(denied());
    }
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
    )
    .map_err(|_| denied())?;
    let (image, _, _) =
        image_identity(&ctx.local.receipt, trust.authority).map_err(|_| denied())?;
    let req = Request {
        op: Operation::Current,
        anchor: ctx.local.checkpoint.anchor,
        tx_id: ctx.journal.tx().id,
        plan_binding: ctx.journal.binding(),
        board_hash: Sha256::digest(ctx.board.as_bytes()).into(),
        boot_id: ctx.observation.boot_id,
        nonce: current_nonce,
        journal_boot_id: ctx.journal.boot_id(),
    };
    let mut stream = connect()?;
    wire::send_route(&mut stream, Purpose::Completion, req)?;
    let (challenge, wants_next) = wire::read_challenge(&mut stream)?;
    if wants_next || challenge == [0; 32] {
        return Err(denied());
    }
    let mut device = report(req, image, trust.rights, false);
    control::sign_report(&mut device, challenge, signer)?;
    wire::send_report(&mut stream, &device, challenge, None)?;
    stream.finish_write()?;
    let receipt: [u8; RECEIPT_BYTES] = wire::read_result(&mut stream, RECEIPT_BYTES)?
        .try_into()
        .map_err(|_| denied())?;
    drop(stream);
    // Refuse a stale/invalid completion before even asking for an offer.
    let mut expected = req.payload()?;
    expected[..8].copy_from_slice(b"TR4CMP1\0");
    if receipt[..expected.len()] != expected {
        return Err(denied());
    }
    let fresh = LocalCheckpoint {
        anchor: req.anchor,
        receipt_sha256: Sha256::digest(receipt).into(),
        boot_floor: req.boot_id,
    };
    verify_local(
        &receipt,
        trust.authority,
        ctx.board,
        ctx.journal,
        fresh,
        ctx.target,
        ctx.observation,
        ctx.actual_image_bytes,
        ctx.recovery_header,
    )
    .map_err(|_| denied())?;
    let next = Request {
        nonce: next_nonce,
        ..req
    };
    let mut stream = connect()?;
    wire::send_route(&mut stream, Purpose::Next, next)?;
    let offer = CompactOffer::read_from(&mut stream)?;
    let permit =
        VerifiedLiveOffer::authorize(ctx, trust, req, &receipt, &offer).map_err(|_| denied())?;
    Ok(PendingLive {
        session: NextSession {
            stream,
            request: next,
            offer,
            plan_binding: permit.binding(),
            image,
            authority: *trust.authority,
            device: *trust.device,
            rights: trust.rights,
        },
        permit,
    })
}

/// One bounded slot for the scan/management handoff. Idle is a single
/// Acquire load; no semaphore, allocation or channel polling on each scan.
/// Both operations are nonblocking, and a rejected post returns its value.
pub struct Mailbox<T> {
    ready: std::sync::atomic::AtomicBool,
    slot: std::sync::Mutex<Option<T>>,
}
impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T> Mailbox<T> {
    pub const fn new() -> Self {
        Self {
            ready: std::sync::atomic::AtomicBool::new(false),
            slot: std::sync::Mutex::new(None),
        }
    }
    pub fn try_post(&self, value: T) -> Result<(), T> {
        use std::sync::atomic::Ordering;
        let Ok(mut slot) = self.slot.try_lock() else {
            return Err(value);
        };
        if slot.is_some() {
            return Err(value);
        }
        *slot = Some(value);
        self.ready.store(true, Ordering::Release);
        Ok(())
    }
    pub fn try_take(&self) -> Option<T> {
        use std::sync::atomic::Ordering;
        if !self.ready.load(Ordering::Acquire) {
            return None;
        }
        let mut slot = self.slot.try_lock().ok()?;
        let out = slot.take();
        self.ready.store(false, Ordering::Release);
        out
    }
}
#[cfg(test)]
mod mailbox_tests {
    use super::*;
    #[test]
    fn bounded_single_slot_and_concurrent_order() {
        let slot = Mailbox::new();
        assert_eq!(slot.try_take(), None);
        assert_eq!(slot.try_post(7), Ok(()));
        assert_eq!(slot.try_post(8), Err(8));
        assert_eq!(slot.try_take(), Some(7));
        assert_eq!(slot.try_take(), None);
        std::thread::scope(|scope| {
            let producer = scope.spawn(|| {
                for i in 0..10_000 {
                    let mut v = i;
                    loop {
                        match slot.try_post(v) {
                            Ok(()) => break,
                            Err(returned) => {
                                v = returned;
                                std::thread::yield_now();
                            }
                        }
                    }
                }
            });
            for i in 0..10_000 {
                loop {
                    if let Some(v) = slot.try_take() {
                        assert_eq!(v, i);
                        break;
                    }
                    std::thread::yield_now();
                }
            }
            producer.join().unwrap();
        });
        assert_eq!(slot.try_take(), None);
    }
}
