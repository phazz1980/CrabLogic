//! Reusable desktop routed update session. No private release signing keys,
//! fixture archive assumptions, listener policy or plaintext transport.
//! Caller provisions the immutable verified package directory and durable
//! authority/ArchiveStore and owns the listener lifetime; each connection
//! independently verifies pinned mTLS, signed live reports and durable CAS.
use super::{archive::ArchiveStore, control::Session, denied, file, Authority, DurableStore};
use crate::direct::{Identity, ServerTls};
use crab_update::{
    control::{Operation, Purpose},
    next_transaction::{CompactOffer, Offer},
    preflight::Rights,
    recovery::{Plan, Transaction},
};
pub use crab_update::recovery::Phase;
use p256::ecdsa::VerifyingKey;
use std::{
    fs::File,
    io::{self, Read},
    net::TcpStream,
    path::Path,
    time::Duration,
};

pub struct ImageTrust<'a> {
    pub main: &'a VerifyingKey,
    pub main_id: &'a str,
    pub recovery: &'a VerifyingKey,
    pub recovery_id: &'a str,
}
pub struct LivePackage {
    plan: Plan,
    compact: CompactOffer,
    main: Vec<u8>,
    recovery: Vec<u8>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SessionPlan {
    Active,
    Old,
}

fn select_session_plan(active: bool, old_complete: bool, resume_only: bool) -> Option<SessionPlan> {
    if active {
        Some(SessionPlan::Active)
    } else if old_complete && !resume_only {
        Some(SessionPlan::Old)
    } else {
        None
    }
}
impl LivePackage {
    /// Reopen the exact package saved before any transaction CAS. Both full
    /// manifests and offline signed compact descriptors are independently
    /// validated, along with exact images. No signing key is needed here.
    /// Caller must preserve this directory durably and restrict its ACL.
    pub fn open(
        root: &Path,
        old: &Plan,
        trust: ImageTrust<'_>,
        rights: Rights,
    ) -> io::Result<Self> {
        file::directory(root)?;
        let read = |name: &str, max: usize| -> io::Result<Vec<u8>> {
            let p = root.join(name);
            file::regular(&p)?;
            let mut b = Vec::new();
            File::open(p)?.take((max + 1) as u64).read_to_end(&mut b)?;
            if b.is_empty() || b.len() > max {
                return Err(denied("invalid bounded package file"));
            }
            Ok(b)
        };
        let raw = read("next-full-offer.bin", 32768)?;
        let mut input = raw.as_slice();
        let full = Offer::read_from(&mut input)?;
        if !input.is_empty() {
            return Err(denied("trailing full offer"));
        }
        let plan = full
            .authorize(
                trust.main,
                trust.main_id,
                trust.recovery,
                trust.recovery_id,
                rights,
            )
            .map_err(io::Error::other)?;
        let raw = read("next-compact-offer.bin", 416)?;
        let mut input = raw.as_slice();
        let compact = CompactOffer::read_from(&mut input)?;
        if !input.is_empty() || compact.transaction != full.transaction {
            return Err(denied("compact transaction mismatch"));
        }
        let checked = compact
            .authorize(
                old.board_id(),
                old.main_image(),
                old.sequence(),
                old.security_epoch(),
                trust.main,
                trust.recovery,
                rights,
            )
            .map_err(io::Error::other)?;
        if checked.binding() != plan.binding()
            || checked.main_image() != plan.main_image()
            || checked.recovery_image() != plan.recovery_image()
            || !plan.matches_old_main(
                old.sequence(),
                old.security_epoch(),
                &old.main_image().sha256,
            )
        {
            return Err(denied("signed full/compact package mismatch"));
        }
        let main = read("target-b.bin", plan.main_image().bytes as usize)?;
        let recovery = read("recovery-target.bin", plan.recovery_image().bytes as usize)?;
        plan.verify_images(main.as_slice(), recovery.as_slice())
            .map_err(io::Error::other)?;
        Ok(Self {
            plan,
            compact,
            main,
            recovery,
        })
    }
    pub fn transaction(&self) -> Transaction {
        self.compact.transaction
    }
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveProgress {
    pub transaction: Transaction,
    pub phase: Phase,
    pub revision: u32,
    pub purpose: Purpose,
    /// A receipt was sent; board-side persistence/reconnect still not confirmed.
    pub completion_receipt_sent: bool,
}
impl<B: DurableStore> Authority<B> {
    /// Serve one bounded actual editor/update connection, selecting the old
    /// or active plan from the durable state, NEVER from the peer's claim.
    /// Old Complete permits Current receipt and the exact offered Next only.
    /// The device proposes the live snapshot digest; there is no fixture
    /// expected-backup file or prior knowledge of the user's project.
    #[allow(clippy::too_many_arguments)]
    pub fn serve_live_session(
        &mut self,
        socket: TcpStream,
        tls: &ServerTls,
        id: &Identity,
        old: &Plan,
        package: &LivePackage,
        archives: &ArchiveStore,
        timeout: Duration,
    ) -> io::Result<LiveProgress> {
        self.serve_live_session_with_progress(
            socket,
            tls,
            id,
            old,
            package,
            archives,
            timeout,
            &|_| {},
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn serve_live_session_with_progress(
        &mut self,
        socket: TcpStream,
        tls: &ServerTls,
        id: &Identity,
        old: &Plan,
        package: &LivePackage,
        archives: &ArchiveStore,
        timeout: Duration,
        events: &dyn Fn(LiveEvent),
    ) -> io::Result<LiveProgress> {
        self.serve_live_session_policy(
            socket, tls, id, old, package, archives, timeout, events, false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn serve_live_session_policy(
        &mut self,
        socket: TcpStream,
        tls: &ServerTls,
        id: &Identity,
        old: &Plan,
        package: &LivePackage,
        archives: &ArchiveStore,
        timeout: Duration,
        events: &dyn Fn(LiveEvent),
        resume_only: bool,
    ) -> io::Result<LiveProgress> {
        let before = self.store.load()?;
        let active = before.journal().tx() == package.transaction()
            && before.valid(package.plan(), self.key.verifying_key());
        let old_complete = before.journal().phase() == Phase::Complete
            && before.valid(old, self.key.verifying_key())
            && before.journal().tx().generation.checked_add(1)
                == Some(package.transaction().generation);
        let selection = select_session_plan(active, old_complete, resume_only)
            .ok_or_else(|| denied("live update state is not permitted"))?;
        let active = selection == SessionPlan::Active;
        let plan = if active { package.plan() } else { old };
        let mut session = Session::accept_routed(socket, tls, id, plan, timeout)?;
        let request = session.request();
        let purpose = session
            .purpose()
            .ok_or_else(|| denied("missing live route"))?;
        let mut completion = false;
        if !active {
            match purpose {
                Purpose::Completion => {
                    let receipt = self.issue_live_completion(old, request, &mut session)?;
                    session.finish(&receipt)?;
                }
                Purpose::Next => {
                    // Validate exact old anchor before advertising the signed
                    // package; no quiesce/grant based on an untrusted request.
                    if request.op != Operation::Current
                        || request.anchor != before.anchor()
                        || request.tx_id != before.journal().tx().id
                    {
                        return Err(denied("stale next request"));
                    }
                    session.send_compact_offer(&package.compact)?;
                    let proposed = session.read_next_proposal(package.transaction())?;
                    let ack = self.begin_next_signed(
                        old,
                        package.plan(),
                        request,
                        proposed,
                        &mut session,
                    )?;
                    session.finish(&ack)?;
                }
                _ => return Err(denied("operation unavailable before Next")),
            }
        } else {
            match purpose {
                Purpose::Grant => {
                    let grant = self.issue_protected(plan, request, &mut session, archives)?;
                    session.finish(&grant)?;
                }
                Purpose::Advance => {
                    let ack =
                        self.advance_protected_signed(plan, request, &mut session, archives)?;
                    session.finish(&ack)?;
                }
                Purpose::MainImage => {
                    self.serve_main_image_progress(
                        plan,
                        session,
                        archives,
                        &package.main,
                        &package.recovery,
                        &mut |sent| {
                            events(LiveEvent::ImageSent {
                                image: ImageTransfer::Main,
                                sent,
                                total: package.main.len(),
                            })
                        },
                    )?;
                }
                Purpose::RecoveryImage => {
                    self.serve_recovery_image_progress(
                        plan,
                        session,
                        archives,
                        &package.main,
                        &package.recovery,
                        &mut |sent| {
                            events(LiveEvent::ImageSent {
                                image: ImageTransfer::Recovery,
                                sent,
                                total: package.recovery.len(),
                            })
                        },
                    )?;
                }
                Purpose::Archive => {
                    self.serve_archive_session(plan, session, archives)?;
                }
                Purpose::Completion => {
                    let receipt = self.issue_local_completion(plan, request, &mut session)?;
                    session.finish(&receipt)?;
                    completion = true;
                }
                Purpose::Next => return Err(denied("nested or replayed Next")),
            }
        }
        let after = self.store.load()?;
        Ok(LiveProgress {
            transaction: after.journal().tx(),
            phase: after.journal().phase(),
            revision: after.journal().revision(),
            purpose,
            completion_receipt_sent: completion,
        })
    }
}

/// The host can only report receipt delivery, not prove it has been stored
/// on the MCU. The editor must reconnect, confirm the normal runtime and
/// required capabilities, then continue with logic upload. A timeout or
/// cancellation keeps the durable transaction for a subsequent resume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiveOutcome {
    ReceiptSent,
    WaitingForResume,
    Cancelled,
}
#[derive(Debug)]
pub enum LiveEvent {
    WaitingForBoard,
    Negotiating,
    DurableProgress(LiveProgress),
    /// Payload written to the transport. The device has not confirmed flash.
    ImageSent {
        image: ImageTransfer,
        sent: usize,
        total: usize,
    },
    SessionDenied(io::ErrorKind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageTransfer {
    Recovery,
    Main,
}
/// Run on an explicitly bound management listener; no discovery/polling
/// server creation, key file reading, signing or fallback is hidden here.
/// `open` reopens the same durable protected authority and archive for each
/// worker. Concurrent MainImage/Advance connections are required by the
/// temporary recovery; their CAS remains serialized by the durable store.
#[allow(clippy::too_many_arguments)]
pub fn run_live_listener<B: DurableStore>(
    listener: &std::net::TcpListener,
    tls: &ServerTls,
    id: &Identity,
    old: &Plan,
    package: &LivePackage,
    open: impl Fn() -> io::Result<(Authority<B>, ArchiveStore)> + Sync,
    deadline: Duration,
    cancel: &std::sync::atomic::AtomicBool,
    events: impl Fn(LiveEvent) + Sync,
) -> io::Result<LiveOutcome> {
    run_live_listener_policy(
        listener, tls, id, old, package, open, deadline, cancel, events, false,
    )
}

/// Resume an existing signed transaction only. A stale or concurrently
/// replaced store can never authorize a new Begin through this listener.
#[allow(clippy::too_many_arguments)]
pub fn run_live_listener_resume<B: DurableStore>(
    listener: &std::net::TcpListener,
    tls: &ServerTls,
    id: &Identity,
    old: &Plan,
    package: &LivePackage,
    open: impl Fn() -> io::Result<(Authority<B>, ArchiveStore)> + Sync,
    deadline: Duration,
    cancel: &std::sync::atomic::AtomicBool,
    events: impl Fn(LiveEvent) + Sync,
) -> io::Result<LiveOutcome> {
    run_live_listener_policy(
        listener, tls, id, old, package, open, deadline, cancel, events, true,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_live_listener_policy<B: DurableStore>(
    listener: &std::net::TcpListener,
    tls: &ServerTls,
    id: &Identity,
    old: &Plan,
    package: &LivePackage,
    open: impl Fn() -> io::Result<(Authority<B>, ArchiveStore)> + Sync,
    deadline: Duration,
    cancel: &std::sync::atomic::AtomicBool,
    events: impl Fn(LiveEvent) + Sync,
    resume_only: bool,
) -> io::Result<LiveOutcome> {
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::Instant,
    };
    if deadline.is_zero() || deadline > Duration::from_secs(900) {
        return Err(denied("invalid bounded live listener deadline"));
    }
    listener.set_nonblocking(true)?;
    let completed = AtomicBool::new(false);
    let active = AtomicUsize::new(0);
    let start = Instant::now();
    std::thread::scope(|scope| -> io::Result<()> {
        while !completed.load(Ordering::Acquire)
            && !cancel.load(Ordering::Acquire)
            && start.elapsed() < deadline
        {
            if active.load(Ordering::Acquire) >= 5 {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let socket = match listener.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(30));
                    continue;
                }
                Err(e) => return Err(e),
            };
            socket.set_nonblocking(false)?;
            active.fetch_add(1, Ordering::AcqRel);
            let active = &active;
            let completed = &completed;
            let open = &open;
            let events = &events;
            scope.spawn(move || {
                let result = (|| -> io::Result<LiveProgress> {
                    let (mut authority, archives) = open()?;
                    authority.serve_live_session_policy(
                        socket,
                        tls,
                        id,
                        old,
                        package,
                        &archives,
                        Duration::from_secs(120),
                        events,
                        resume_only,
                    )
                })();
                match result {
                    Ok(progress) => {
                        if progress.completion_receipt_sent {
                            completed.store(true, Ordering::Release);
                        }
                        events(LiveEvent::DurableProgress(progress));
                    }
                    Err(e) => events(LiveEvent::SessionDenied(e.kind())),
                }
                active.fetch_sub(1, Ordering::AcqRel);
            });
        }
        Ok(())
    })?;
    Ok(if completed.load(Ordering::Acquire) {
        LiveOutcome::ReceiptSent
    } else if cancel.load(Ordering::Acquire) {
        LiveOutcome::Cancelled
    } else {
        LiveOutcome::WaitingForResume
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_never_selects_old_complete_for_a_new_offer() {
        assert_eq!(select_session_plan(false, true, true), None);
        assert_eq!(
            select_session_plan(false, true, false),
            Some(SessionPlan::Old)
        );
        assert_eq!(
            select_session_plan(true, false, true),
            Some(SessionPlan::Active)
        );
        // The exact next transaction may already be Complete while the
        // board is still waiting for its signed completion receipt.
        assert_eq!(
            select_session_plan(true, true, true),
            Some(SessionPlan::Active)
        );
        assert_eq!(select_session_plan(false, false, true), None);
    }
}
