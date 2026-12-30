//! Independent desktop authority. The control and archive modules provide
//! pinned mTLS transport; Windows SQLite provides transactional local CAS.
//! Physical trust and provisioning remain explicit platform boundaries.
use crab_update::{
    next_transaction::NextIntent,
    preflight::Slot,
    recovery::{Evidence, Journal, Layout, Phase, Plan},
    recovery_journal::{record_digest, Anchor, RecordSlot},
};
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use sha2::{Digest, Sha256};
use std::io;
pub mod archive;
pub(crate) mod archive_format;
pub mod control;
pub mod file;
pub mod live;
#[cfg(windows)]
pub mod windows_sqlite;

pub const MAX_NONCES: usize = 1024;
fn denied(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}
fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub use crab_update::control::{
    AuthenticatedDevice, Operation, Prepared, Request, GRANT_BYTES, PAYLOAD_BYTES,
};
pub trait AuthenticatedTransport {
    fn authenticate(
        &mut self,
        request: &Request,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedDevice>;
}

/// A distinct next-generation attestation: old Current and exact
/// prepared successor must be separately signed on the same challenge.
pub struct AuthenticatedNext {
    pub current: AuthenticatedDevice,
    pub intent: NextIntent,
    pub signature: [u8; 64],
}
pub trait AuthenticatedNextTransport {
    fn authenticate_next(
        &mut self,
        current: &Request,
        intent: &NextIntent,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedNext>;
}
struct NextTransport<'a, T: AuthenticatedNextTransport> {
    transport: &'a mut T,
    intent: NextIntent,
    proof: Option<(AuthenticatedNext, [u8; 32])>,
}
impl<T: AuthenticatedNextTransport> AuthenticatedTransport for NextTransport<'_, T> {
    fn authenticate(
        &mut self,
        request: &Request,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedDevice> {
        let proof = self
            .transport
            .authenticate_next(request, &self.intent, challenge)?;
        let current = proof.current.clone();
        self.proof = Some((proof, challenge));
        Ok(current)
    }
}

/// A snapshot is one trusted device/transaction. Provisioning is an offline
/// administrative operation; do NOT create a fresh state on missing storage.
/// A backend may retain the opaque object or use the bounded codec below.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct State {
    journal: Journal,
    anchor: Anchor,
    board_hash: [u8; 32],
    authority_hash: [u8; 32],
    device_key_hash: [u8; 32],
    last_boot: u64,
    nonces: Vec<[u8; 32]>,
}
impl State {
    /// Caller must supply the independently obtained actual generation floor
    /// and canonical anchored journal from an authenticated provisioning process.
    /// No remote reinitialization/reset API.
    pub fn provision(
        plan: &Plan,
        journal: Journal,
        anchor: Anchor,
        floor: u64,
        authority: &VerifyingKey,
        device_key_hash: [u8; 32],
    ) -> io::Result<Self> {
        let state = Self {
            last_boot: journal.boot_id(),
            journal,
            anchor,
            board_hash: hash(plan.board_id().as_bytes()),
            authority_hash: hash(authority.to_encoded_point(false).as_bytes()),
            device_key_hash,
            nonces: vec![],
        };
        if state.journal.tx().generation != floor || !state.valid(plan, authority) {
            return Err(denied("invalid trusted provisioning"));
        }
        Ok(state)
    }
    fn valid(&self, plan: &Plan, key: &VerifyingKey) -> bool {
        let Anchor::Committed {
            generation,
            revision,
            sha256,
            ..
        } = self.anchor
        else {
            return false;
        };
        plan.chip() == "esp32c6"
            && plan.layout()
                == (Layout {
                    main_offset: 0x10000,
                    main_bytes: 0x260000,
                    recovery_offset: 0x270000,
                    recovery_bytes: 0xC0000,
                })
            && self.journal.matches(plan)
            && generation == self.journal.tx().generation
            && revision == self.journal.revision()
            && record_digest(&self.journal) == Some(sha256)
            && self.board_hash == hash(plan.board_id().as_bytes())
            && self.authority_hash == hash(key.to_encoded_point(false).as_bytes())
            && !plan.is_image_key(key)
            && self.device_key_hash != [0; 32]
            && self.device_key_hash != self.authority_hash
            && self.last_boot >= self.journal.boot_id()
            && self.nonces.len() <= MAX_NONCES
    }
    // Structural checks independent of a trusted Plan; Authority still
    // checks Plan, pins, authenticated evidence and legal phase transition.
    fn structurally_consistent(&self) -> bool {
        let Anchor::Committed {
            generation,
            revision,
            sha256,
            ..
        } = self.anchor
        else {
            return false;
        };
        generation == self.journal.tx().generation
            && revision == self.journal.revision()
            && record_digest(&self.journal) == Some(sha256)
            && self.board_hash != [0; 32]
            && self.authority_hash != [0; 32]
            && self.device_key_hash != [0; 32]
            && self.device_key_hash != self.authority_hash
            && self.last_boot >= self.journal.boot_id()
            && self.nonces.len() <= MAX_NONCES
    }
    // Atomic file CAS cannot rewind a valid state through its public API.
    // This is defense in depth, NOT authorization of arbitrary transitions
    // or protection from external replacement of both file and host trust.
    fn permits_disk_successor(&self, next: &Self) -> bool {
        if !self.structurally_consistent()
            || !next.structurally_consistent()
            || self.board_hash != next.board_hash
            || self.authority_hash != next.authority_hash
            || self.device_key_hash != next.device_key_hash
            || self.last_boot > next.last_boot
            || next
                .nonces
                .last()
                .is_none_or(|n| *n == [0; 32] || self.nonces.contains(n))
        {
            return false;
        }
        let (
            Anchor::Committed {
                slot: old_slot,
                revision: old_revision,
                ..
            },
            Anchor::Committed {
                slot: new_slot,
                revision: new_revision,
                ..
            },
        ) = (self.anchor, next.anchor)
        else {
            return false;
        };
        if self.journal.tx().generation != next.journal.tx().generation {
            // Exact successor only, not a way to reprovision missing
            // storage or resume an interrupted transition with a new tx.
            return self.journal.phase() == Phase::Complete
                && next.journal.phase() == Phase::Prepared
                && self.journal.tx().generation.checked_add(1)
                    == Some(next.journal.tx().generation)
                && self.journal.tx().id != next.journal.tx().id
                // Identical immutable releases can keep their plan binding.
                // begin_next verifies the fresh device-signed intent and the
                // exact current receipt; the transaction id and generation,
                // inactive anchor, revision and fresh nonce remain mandatory.
                && old_slot != new_slot
                && new_revision == 0
                && next.journal.boot_id() == 0
                && next.nonces.len() == 1;
        }
        if self.journal.tx() != next.journal.tx()
            || self.journal.backup() != next.journal.backup()
            || self.journal.binding() != next.journal.binding()
            || next.nonces.len() != self.nonces.len() + 1
            || !next.nonces.starts_with(&self.nonces)
        {
            return false;
        }
        if self.anchor == next.anchor {
            return self.journal == next.journal;
        }
        old_slot != new_slot && old_revision.checked_add(1) == Some(new_revision)
    }
    pub fn journal(&self) -> &Journal {
        &self.journal
    }
    pub fn anchor(&self) -> Anchor {
        self.anchor
    }
    /// Bounded local-only codec, not authentication. Store bytes on protected
    /// desktop storage; reject corrupted/absent data, never auto-provision.
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let j = serde_json::to_vec(&self.journal).map_err(io::Error::other)?;
        if j.len() > 2048 || self.nonces.len() > MAX_NONCES {
            return Err(denied("state too large"));
        }
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = self.anchor
        else {
            return Err(denied("empty anchor"));
        };
        let mut b = Vec::new();
        b.extend_from_slice(b"TR4AUTH1");
        b.push(match slot {
            RecordSlot::A => 1,
            RecordSlot::B => 2,
        });
        b.extend_from_slice(&generation.to_le_bytes());
        b.extend_from_slice(&revision.to_le_bytes());
        b.extend_from_slice(&sha256);
        b.extend_from_slice(&self.board_hash);
        b.extend_from_slice(&self.authority_hash);
        b.extend_from_slice(&self.device_key_hash);
        b.extend_from_slice(&self.last_boot.to_le_bytes());
        b.extend_from_slice(&(j.len() as u32).to_le_bytes());
        b.extend_from_slice(&(self.nonces.len() as u32).to_le_bytes());
        b.extend_from_slice(&j);
        for n in &self.nonces {
            b.extend_from_slice(n);
        }
        b.extend_from_slice(&hash(&b));
        Ok(b)
    }
    pub fn decode(b: &[u8]) -> io::Result<Self> {
        const HEADER: usize = 165;
        if b.len() < HEADER + 32
            || b.len() > HEADER + 2048 + MAX_NONCES * 32 + 32
            || &b[..8] != b"TR4AUTH1"
            || hash(&b[..b.len() - 32]) != b[b.len() - 32..]
        {
            return Err(denied("invalid authority state"));
        }
        let slot = match b[8] {
            1 => RecordSlot::A,
            2 => RecordSlot::B,
            _ => return Err(denied("invalid slot")),
        };
        let jlen = u32::from_le_bytes(b[157..161].try_into().unwrap()) as usize;
        let nlen = u32::from_le_bytes(b[161..165].try_into().unwrap()) as usize;
        if jlen > 2048 || nlen > MAX_NONCES || b.len() != HEADER + jlen + nlen * 32 + 32 {
            return Err(denied("invalid state lengths"));
        }
        let journal = Journal::decode(&b[HEADER..HEADER + jlen]).map_err(io::Error::other)?;
        let mut nonces = Vec::with_capacity(nlen);
        for bytes in b[HEADER + jlen..b.len() - 32].as_chunks::<32>().0 {
            let n = *bytes;
            if n == [0; 32] || nonces.contains(&n) {
                return Err(denied("invalid nonce history"));
            }
            nonces.push(n);
        }
        Ok(Self {
            journal,
            anchor: Anchor::Committed {
                slot,
                generation: u64::from_le_bytes(b[9..17].try_into().unwrap()),
                revision: u32::from_le_bytes(b[17..21].try_into().unwrap()),
                sha256: b[21..53].try_into().unwrap(),
            },
            board_hash: b[53..85].try_into().unwrap(),
            authority_hash: b[85..117].try_into().unwrap(),
            device_key_hash: b[117..149].try_into().unwrap(),
            last_boot: u64::from_le_bytes(b[149..157].try_into().unwrap()),
            nonces,
        })
    }
}
/// Atomic, durable, independently protected desktop CAS. Exclusive logical
/// writer, load is authoritative, missing state is an error. On error CAS
/// may have committed; no grant is returned and next request reloads.
/// This API does not claim Windows filesystem durability or physical anti-rollback.
pub trait DurableStore {
    fn load(&mut self) -> io::Result<State>;
    fn compare_exchange(&mut self, expected: &State, next: &State) -> io::Result<bool>;
}
pub struct Authority<B> {
    store: B,
    key: SigningKey,
    device_key: VerifyingKey,
}
impl<B: DurableStore> Authority<B> {
    pub fn new(store: B, key: SigningKey, device_key: VerifyingKey) -> Self {
        Self {
            store,
            key,
            device_key,
        }
    }
    pub fn into_inner(self) -> B {
        self.store
    }
    fn checked(
        &mut self,
        plan: &Plan,
        request: &Request,
        transport: &mut impl AuthenticatedTransport,
    ) -> io::Result<(State, AuthenticatedDevice)> {
        self.checked_inner(plan, request, transport, false, false)
    }
    fn checked_inner(
        &mut self,
        plan: &Plan,
        request: &Request,
        transport: &mut impl AuthenticatedTransport,
        beginning_next: bool,
        live_read: bool,
    ) -> io::Result<(State, AuthenticatedDevice)> {
        let state = self.store.load()?;
        if (live_read
            && (beginning_next
                || request.op != Operation::Current
                || state.journal.phase() != Phase::Complete))
            || !state.valid(plan, self.key.verifying_key())
            || request.anchor != state.anchor
            || request.tx_id != state.journal.tx().id
            || request.plan_binding != plan.binding()
            || request.board_hash != state.board_hash
            || request.journal_boot_id != state.journal.boot_id()
            || request.boot_id == 0
            || request.boot_id < state.last_boot
            || request.nonce == [0; 32]
            || state.nonces.contains(&request.nonce)
            || (state.nonces.len() >= MAX_NONCES
                && !(beginning_next
                    && state.journal.phase() == Phase::Complete
                    && request.op == Operation::Current))
            || !request.op.permitted(state.journal.phase())
        {
            return Err(denied("stale or unauthorized request"));
        }
        let mut challenge = [0; 32];
        getrandom::getrandom(&mut challenge)
            .map_err(|_| denied("cannot generate fresh authority challenge"))?;
        let auth = transport.authenticate(request, challenge)?;
        let sig = Signature::from_slice(&auth.signature)
            .map_err(|_| denied("malformed device proof signature"))?;
        if plan.is_image_key(&self.device_key)
            || hash(self.device_key.to_encoded_point(false).as_bytes()) != state.device_key_hash
            || self
                .device_key
                .verify(&auth.signing_bytes(challenge)?, &sig)
                .is_err()
        {
            return Err(denied("device proof authentication failed"));
        }
        let new_main = matches!(
            request.op,
            Operation::MainConfirm
                | Operation::Handoff
                | Operation::RestoreOwn
                | Operation::RestoreComplete
        ) || (request.op == Operation::Current
            && (matches!(
                state.journal.phase(),
                Phase::MainConfirmed | Phase::Handoff | Phase::Restoring | Phase::Complete
            ) || (state.journal.phase() == Phase::MainTrial && auth.running == Slot::A)));
        let recovery_probe = request.op == Operation::Current
            && state.journal.phase() == Phase::RecoveryStaged
            && auth.running == Slot::B;
        let old_main = matches!(
            state.journal.phase(),
            Phase::Prepared | Phase::BackupDurable | Phase::RecoveryOwned | Phase::RecoveryStaged
        ) && request.op != Operation::RecoveryConfirm
            && !recovery_probe;
        let (expected_image, expected_slot) = if old_main {
            if auth.image.bytes == 0
                || auth.image.bytes > plan.layout().main_bytes
                || auth.image.sha256 != plan.old_main_sha256()
            {
                return Err(denied("old main measurement mismatch"));
            }
            (auth.image, Slot::A)
        } else if new_main {
            if request.boot_id < state.journal.boot_id()
                || (state.journal.phase() == Phase::MainTrial
                    && request.boot_id == state.journal.boot_id())
            {
                return Err(denied("new main boot must follow recovery boot"));
            }
            (plan.main_image(), Slot::A)
        } else {
            (plan.recovery_image(), Slot::B)
        };
        if (request.op == Operation::RecoveryConfirm || recovery_probe)
            && request.boot_id <= state.last_boot
        {
            return Err(denied("recovery boot must follow old main boot"));
        }
        if auth.request != *request
            || auth.device_key_hash != state.device_key_hash
            || auth.image != expected_image
            || auth.running != expected_slot
            || auth.selected != expected_slot
            || !auth.confirmed
            || (!auth.maintenance && !live_read)
            || !auth.rights.authenticated
            || !auth.rights.core
            || !auth.rights.components
        {
            return Err(denied("invalid authenticated device proof"));
        }
        Ok((state, auth))
    }
    fn commit(&mut self, old: &State, new: &State) -> io::Result<()> {
        if !self.store.compare_exchange(old, new)? || self.store.load()? != *new {
            return Err(denied("authority CAS conflict or unknown outcome"));
        }
        Ok(())
    }
    /// Repeated OTA: old Complete still authoritative until exact new
    /// inactive Prepared readback and Current are both authenticated.
    /// No grant or local reset on unknown CAS outcome. A signed Current
    /// for the new anchor must subsequently reconcile it on the device.
    pub fn begin_next(
        &mut self,
        old_plan: &Plan,
        new_plan: &Plan,
        current: Request,
        intent: NextIntent,
        transport: &mut impl AuthenticatedNextTransport,
    ) -> io::Result<Journal> {
        if current.op != Operation::Current {
            return Err(denied("next transaction requires Current"));
        }
        let mut bridge = NextTransport {
            transport,
            intent,
            proof: None,
        };
        let (old, auth) = self.checked_inner(old_plan, &current, &mut bridge, true, false)?;
        if old.journal.phase() != Phase::Complete
            || auth.prepared.is_some()
            || new_plan.is_image_key(self.key.verifying_key())
            || new_plan.is_image_key(&self.device_key)
        {
            return Err(denied("old transaction not Complete or key role conflict"));
        }
        let (expected, journal) = NextIntent::prepare(
            &old.journal,
            old.anchor,
            old_plan.board_id(),
            old_plan.main_image(),
            old_plan.sequence(),
            old_plan.security_epoch(),
            new_plan,
            intent.transaction,
            intent.backup,
        )
        .map_err(io::Error::other)?;
        let (report, challenge) = bridge.proof.ok_or_else(|| denied("missing next proof"))?;
        if intent != expected || report.intent != expected {
            return Err(denied("prepared next record mismatch"));
        }
        let signature = Signature::from_slice(&report.signature)
            .map_err(|_| denied("malformed next signature"))?;
        let transcript = expected
            .signing_bytes(&auth.signing_bytes(challenge)?)
            .map_err(io::Error::other)?;
        self.device_key
            .verify(&transcript, &signature)
            .map_err(|_| denied("next proof authentication failed"))?;
        let mut next = old.clone();
        next.journal = journal.clone();
        next.anchor = expected.prepared_anchor;
        next.last_boot = current.boot_id;
        next.nonces = vec![current.nonce];
        if !next.valid(new_plan, self.key.verifying_key()) || !old.permits_disk_successor(&next) {
            return Err(denied("illegal generation successor"));
        }
        self.commit(&old, &next)?;
        Ok(journal)
    }

    /// Return a signed exact CAS acknowledgement only after the durable
    /// next-generation journal commit. This is not an operation grant.
    pub fn begin_next_signed(
        &mut self,
        old_plan: &Plan,
        new_plan: &Plan,
        request: Request,
        intent: NextIntent,
        transport: &mut impl AuthenticatedNextTransport,
    ) -> io::Result<[u8; crab_update::control::COMMIT_BYTES]> {
        self.begin_next(old_plan, new_plan, request, intent, transport)?;
        self.sign_commit(request, intent.prepared_anchor)
    }
    fn sign_commit(
        &self,
        request: Request,
        anchor: Anchor,
    ) -> io::Result<[u8; crab_update::control::COMMIT_BYTES]> {
        let payload = crab_update::control::commit_payload(request, anchor)?;
        let signature: Signature = self.key.sign(&payload);
        let mut b = [0; crab_update::control::COMMIT_BYTES];
        b[..payload.len()].copy_from_slice(&payload);
        b[payload.len()..].copy_from_slice(&signature.to_bytes());
        Ok(b)
    }
    /// Issue compact offline receipt only for a freshly authenticated
    /// Complete transaction. No signature for an older/incomplete image,
    /// and nonce consumption is committed before the receipt is returned.
    pub fn issue_local_completion(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
    ) -> io::Result<[u8; crab_update::local_completion::RECEIPT_BYTES]> {
        self.issue_completion_inner(plan, request, transport, false)
    }
    /// A live running Complete may obtain only a fresh signed read-only
    /// receipt before it decides whether to stop. It must not pretend to be
    /// quiesced. No archive grant, operation grant or transition can use
    /// this exception; all still require actual maintenance evidence.
    pub fn issue_live_completion(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
    ) -> io::Result<[u8; crab_update::local_completion::RECEIPT_BYTES]> {
        self.issue_completion_inner(plan, request, transport, true)
    }
    fn issue_completion_inner(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        live_read: bool,
    ) -> io::Result<[u8; crab_update::local_completion::RECEIPT_BYTES]> {
        let (old, auth) = self.checked_inner(plan, &request, transport, false, live_read)?;
        if request.op != Operation::Current
            || old.journal.phase() != Phase::Complete
            || auth.prepared.is_some()
        {
            return Err(denied("local checkpoint requires Complete"));
        }
        let payload = crab_update::local_completion::payload(
            plan,
            &old.journal,
            old.anchor,
            request.boot_id,
            request.nonce,
        )
        .map_err(io::Error::other)?;
        let mut next = old.clone();
        next.last_boot = request.boot_id;
        next.nonces.push(request.nonce);
        self.commit(&old, &next)?;
        let sig: Signature = self.key.sign(&payload);
        let mut out = [0; crab_update::local_completion::RECEIPT_BYTES];
        out[..payload.len()].copy_from_slice(&payload);
        out[payload.len()..].copy_from_slice(&sig.to_bytes());
        Ok(out)
    }

    /// One archive session, authenticated independently by the authority
    /// and on the data channel by the registered board TLS certificate.
    /// The Current nonce is consumed durably before accepting bytes.
    /// A failed transfer must obtain a fresh Current request. This verifies
    /// lab transfers too, but lab storage cannot authorize protected CAS.
    #[allow(clippy::too_many_arguments)]
    pub fn serve_archive(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        archives: &archive::ArchiveStore,
        socket: std::net::TcpStream,
        tls: &crate::direct::ServerTls,
        identity: &crate::direct::Identity,
        timeout: std::time::Duration,
    ) -> io::Result<()> {
        let (old, auth) = self.checked(plan, &request, transport)?;
        if request.op != Operation::Current
            || auth.prepared.is_some()
            || !matches!(old.journal.phase(), Phase::Prepared | Phase::Restoring)
        {
            return Err(denied("archive session requires authorized Current"));
        }
        let mut new = old.clone();
        new.last_boot = request.boot_id;
        new.nonces.push(request.nonce);
        self.commit(&old, &new)?;
        archives.transfer(plan, &new, request, socket, tls, identity, timeout)
    }

    /// One pinned mTLS connection carries the fresh signed report and
    /// the actual archive; consume the nonce before receiving archive bytes.
    pub fn serve_archive_session(
        &mut self,
        plan: &Plan,
        mut session: control::Session,
        archives: &archive::ArchiveStore,
    ) -> io::Result<()> {
        let request = session.request();
        let (old, auth) = self.checked(plan, &request, &mut control::ArchiveAuth(&mut session))?;
        if request.op != Operation::Current
            || auth.prepared.is_some()
            || !matches!(old.journal.phase(), Phase::Prepared | Phase::Restoring)
        {
            return Err(denied("archive session requires authorized Current"));
        }
        let mut new = old.clone();
        new.last_boot = request.boot_id;
        new.nonces.push(request.nonce);
        self.commit(&old, &new)?;
        archives.exchange(plan, &new, request, &mut session)?;
        session.finish_archive()
    }
    /// Authenticated read-only source snapshot; a caller cannot substitute
    /// an arbitrary archive. Verify again after loading bounded bytes.
    fn protected_archive_bytes(
        plan: &Plan,
        old: &State,
        archives: &archive::ArchiveStore,
    ) -> io::Result<Vec<u8>> {
        use std::io::Read;
        archives.require_protected(plan, old)?;
        let n = old.journal.backup().bytes as usize;
        if n > crab_update::archive_wire::MAX_ARCHIVE as usize {
            return Err(denied("archive exceeds bound"));
        }
        let mut bytes = Vec::with_capacity(n);
        archives
            .verified(plan, old)?
            .take(n as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() != n || old.journal.backup().verify(bytes.as_slice()).is_err() {
            return Err(denied("archive readback mismatch"));
        }
        Ok(bytes)
    }
    fn commit_image_nonce(&mut self, old: &State, req: Request) -> io::Result<[u8; GRANT_BYTES]> {
        let mut next = old.clone();
        next.last_boot = req.boot_id;
        next.nonces.push(req.nonce);
        let payload = req.payload()?;
        self.commit(old, &next)?;
        let sig: Signature = self.key.sign(&payload);
        let mut out = [0; GRANT_BYTES];
        out[..PAYLOAD_BYTES].copy_from_slice(&payload);
        out[PAYLOAD_BYTES..].copy_from_slice(&sig.to_bytes());
        Ok(out)
    }
    /// Stream main only to the actual verified recovery under same mTLS
    /// session. Existing TR4RX1 receiver checks signatures, exact payload
    /// and transitions MainWriting durably before any erase.
    pub fn serve_main_image_session(
        &mut self,
        plan: &Plan,
        session: control::Session,
        archives: &archive::ArchiveStore,
        main: &[u8],
        recovery: &[u8],
    ) -> io::Result<crate::transient_frame::FrameSent> {
        self.serve_main_image_progress(plan, session, archives, main, recovery, &mut |_| {})
    }

    pub fn serve_main_image_progress(
        &mut self,
        plan: &Plan,
        mut session: control::Session,
        archives: &archive::ArchiveStore,
        main: &[u8],
        recovery: &[u8],
        progress: &mut dyn FnMut(usize),
    ) -> io::Result<crate::transient_frame::FrameSent> {
        use crate::transient_frame::{AuthenticatedRecovery, LiveRecovery};
        use crab_update::control::Purpose;
        let req = session.request();
        if session.purpose() != Some(Purpose::MainImage) || req.op != Operation::Current {
            return Err(denied("wrong main transfer purpose"));
        }
        let (old, auth) = self.checked(plan, &req, &mut session)?;
        if !matches!(
            old.journal.phase(),
            Phase::RecoveryReady | Phase::MainWriting
        ) || auth.prepared.is_some()
        {
            return Err(denied("main transfer phase"));
        }
        let backup = Self::protected_archive_bytes(plan, &old, archives)?;
        plan.verify_images(main, recovery)
            .map_err(io::Error::other)?;
        let grant = self.commit_image_nonce(&old, req)?;
        let proof = AuthenticatedRecovery {
            board_id: plan.board_id().into(),
            current_journal: old.journal.clone(),
            generation_floor: old.journal.tx().generation,
            proof: crab_update::recovery::Proof {
                tx: old.journal.tx(),
                revision: old.journal.revision(),
                value: LiveRecovery {
                    image: auth.image,
                    boot_id: req.boot_id,
                    running: auth.running,
                    selected: auth.selected,
                    confirmed: auth.confirmed,
                    maintenance: auth.maintenance,
                    rights: auth.rights,
                    verified_backup: old.journal.backup(),
                },
            },
        };
        let mut transfer = control::MainTransfer {
            session,
            grant,
            proof: Some(proof),
        };
        let (mut m, mut r, mut b) = (
            io::Cursor::new(main),
            io::Cursor::new(recovery),
            io::Cursor::new(backup),
        );
        crate::transient_frame::send_with_progress(
            &mut transfer,
            plan,
            &old.journal,
            &mut crate::recovery::Sources {
                main: &mut m,
                recovery: &mut r,
                backup: &mut b,
            },
            progress,
        )
    }
    /// Send only the exact independently signed temporary recovery image
    /// to the measured old main in RecoveryOwned after protected backup.
    pub fn serve_recovery_image_session(
        &mut self,
        plan: &Plan,
        session: control::Session,
        archives: &archive::ArchiveStore,
        main: &[u8],
        recovery: &[u8],
    ) -> io::Result<()> {
        self.serve_recovery_image_progress(plan, session, archives, main, recovery, &mut |_| {})
    }

    pub fn serve_recovery_image_progress(
        &mut self,
        plan: &Plan,
        mut session: control::Session,
        archives: &archive::ArchiveStore,
        main: &[u8],
        recovery: &[u8],
        progress: &mut dyn FnMut(usize),
    ) -> io::Result<()> {
        use crab_update::{control::Purpose, manifest::MAX_MANIFEST};
        use std::io::Write;
        let req = session.request();
        if session.purpose() != Some(Purpose::RecoveryImage) || req.op != Operation::RecoveryStage {
            return Err(denied("wrong recovery transfer purpose"));
        }
        let (old, auth) = self.checked(plan, &req, &mut session)?;
        if old.journal.phase() != Phase::RecoveryOwned || auth.prepared.is_some() {
            return Err(denied("recovery transfer phase"));
        }
        archives.require_protected(plan, &old)?;
        plan.verify_images(main, recovery)
            .map_err(io::Error::other)?;
        let (m, ms) = plan.main_manifest();
        let (r, rs) = plan.recovery_manifest();
        if m.is_empty()
            || r.is_empty()
            || m.len() > MAX_MANIFEST
            || r.len() > MAX_MANIFEST
            || ms.len() != 64
            || rs.len() != 64
            || recovery.is_empty()
            || recovery.len() & 15 != 0
        {
            return Err(denied("bad recovery frame bounds"));
        }
        let grant = self.commit_image_nonce(&old, req)?;
        session.write_image_grant(&grant)?;
        let mut h = [0; 48];
        h[..8].copy_from_slice(b"TR4RS1\0\0");
        h[8..12].copy_from_slice(&(m.len() as u32).to_le_bytes());
        h[12..16].copy_from_slice(&(r.len() as u32).to_le_bytes());
        h[16..20].copy_from_slice(&(recovery.len() as u32).to_le_bytes());
        h[20..28].copy_from_slice(&old.journal.tx().generation.to_le_bytes());
        h[28..44].copy_from_slice(&old.journal.tx().id);
        h[44..48].copy_from_slice(&old.journal.revision().to_le_bytes());
        for block in [&h[..], m, ms, r, rs] {
            for chunk in block.chunks(2048) {
                session.write_all(chunk)?;
            }
        }
        let mut sent = 0;
        progress(0);
        for chunk in recovery.chunks(2048) {
            session.write_all(chunk)?;
            sent += chunk.len();
            progress(sent);
        }
        session.flush()?;
        session.finish_image()
    }
    /// Production grant path: requires independently verified, durable,
    /// immutable archive bytes before any reservation/destructive step.
    pub fn issue_protected(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        archives: &archive::ArchiveStore,
    ) -> io::Result<[u8; GRANT_BYTES]> {
        self.issue_inner(plan, request, transport, Some(archives))
    }

    /// Explicit bench-only grant path; no production durability guarantee.
    /// Grant permission for this precise current state; never implies a state
    /// transition. Nonce consumption is durable BEFORE signing.
    pub fn issue_lab(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
    ) -> io::Result<[u8; GRANT_BYTES]> {
        self.issue_inner(plan, request, transport, None)
    }

    fn issue_inner(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        archives: Option<&archive::ArchiveStore>,
    ) -> io::Result<[u8; GRANT_BYTES]> {
        let (old, auth) = self.checked(plan, &request, transport)?;
        if let Some(archives) = archives {
            if !matches!(old.journal.phase(), Phase::Prepared | Phase::Complete)
                || request.op != Operation::Current
            {
                archives.require_protected(plan, &old)?;
            }
        }
        if matches!(
            request.op,
            Operation::MainConfirm | Operation::RecoveryConfirm
        ) || auth.prepared.is_some()
        {
            return Err(denied("unexpected prepared evidence"));
        }
        let mut new = old.clone();
        // Read-only Recovery probe in RecoveryStaged is for crash
        // reconciliation. Keep old-main boot floor until RecoveryConfirm
        // commits the new boot; consume the nonce durably either way.
        if !(request.op == Operation::Current
            && old.journal.phase() == Phase::RecoveryStaged
            && auth.running == Slot::B)
        {
            new.last_boot = request.boot_id;
        }
        new.nonces.push(request.nonce);
        let payload = request.payload()?;
        self.commit(&old, &new)?;
        let signature: Signature = self.key.sign(&payload);
        let mut result = [0; GRANT_BYTES];
        result[..PAYLOAD_BYTES].copy_from_slice(&payload);
        result[PAYLOAD_BYTES..].copy_from_slice(&signature.to_bytes());
        Ok(result)
    }
    /// Commit only exact authenticated prepared inactive record readback and
    /// legal evidence. No grant is made for an uncommitted successor.
    pub fn advance_protected(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        archives: &archive::ArchiveStore,
    ) -> io::Result<Journal> {
        self.advance_inner(plan, request, transport, Some(archives))
    }

    pub fn advance_protected_signed(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        archives: &archive::ArchiveStore,
    ) -> io::Result<[u8; crab_update::control::COMMIT_BYTES]> {
        let journal = self.advance_protected(plan, request, transport, archives)?;
        let anchor = self.store.load()?.anchor;
        if record_digest(&journal)
            != match anchor {
                Anchor::Committed { sha256, .. } => Some(sha256),
                _ => None,
            }
        {
            return Err(denied("committed anchor mismatch"));
        }
        self.sign_commit(request, anchor)
    }
    /// Explicit lab-only CAS; lab caller verifies its synthetic backup.
    pub fn advance_lab(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
    ) -> io::Result<Journal> {
        self.advance_inner(plan, request, transport, None)
    }

    fn advance_inner(
        &mut self,
        plan: &Plan,
        request: Request,
        transport: &mut impl AuthenticatedTransport,
        archives: Option<&archive::ArchiveStore>,
    ) -> io::Result<Journal> {
        let (old, auth) = self.checked(plan, &request, transport)?;
        if let Some(archives) = archives {
            archives.require_protected(plan, &old)?;
        }
        let prepared = auth
            .prepared
            .ok_or_else(|| denied("missing independently authenticated prepared record"))?;
        let evidence = prepared.proof.value;
        match (request.op, evidence) {
            (Operation::MainWrite, Evidence::MainWriteIntent { boot_id, .. })
                if boot_id == request.boot_id => {}
            (Operation::MainStaged, Evidence::MainReadback(_)) => {}
            (Operation::MainTrial, Evidence::MainTrialIntent) => {}
            (
                Operation::MainConfirm,
                Evidence::MainBoot {
                    image,
                    boot_id,
                    confirmed: true,
                },
            ) if image == auth.image && boot_id == request.boot_id => {}
            (Operation::BackupDurable, Evidence::BackupDurable(b)) if b == old.journal.backup() => {
            }
            (Operation::RecoveryOwn, Evidence::RecoveryOwned) => {}
            (Operation::RecoveryStage, Evidence::RecoveryReadback(i))
                if i == plan.recovery_image() => {}
            (
                Operation::RecoveryConfirm,
                Evidence::RecoveryBoot {
                    image,
                    boot_id,
                    confirmed: true,
                },
            ) if image == auth.image && boot_id == request.boot_id => {}
            (
                Operation::Handoff,
                Evidence::HandoffDurable {
                    main,
                    backup,
                    boot_id,
                    running: Slot::A,
                    selected: Slot::A,
                    confirmed: true,
                    ..
                },
            ) if main == auth.image
                && backup == old.journal.backup()
                && boot_id == request.boot_id => {}
            (Operation::RestoreOwn, Evidence::RestoreOwnership) => {}
            (Operation::RestoreComplete, Evidence::RestoreReadback(b))
                if b == old.journal.backup() => {}
            _ => return Err(denied("operation cannot commit this transition")),
        }
        let journal = old
            .journal
            .next(plan, prepared.proof)
            .map_err(io::Error::other)?;
        let Anchor::Committed { slot, .. } = old.anchor else {
            return Err(denied("missing anchor"));
        };
        let anchor = Anchor::Committed {
            slot: match slot {
                RecordSlot::A => RecordSlot::B,
                RecordSlot::B => RecordSlot::A,
            },
            generation: journal.tx().generation,
            revision: journal.revision(),
            sha256: record_digest(&journal).ok_or_else(|| denied("record encoding failed"))?,
        };
        if prepared.anchor != anchor {
            return Err(denied("prepared inactive record SHA/slot mismatch"));
        }
        let mut new = old.clone();
        new.anchor = anchor;
        new.journal = journal.clone();
        new.last_boot = request.boot_id;
        new.nonces.push(request.nonce);
        self.commit(&old, &new)?;
        Ok(journal)
    }
}
