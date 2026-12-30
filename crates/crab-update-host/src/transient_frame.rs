//! Input-only TR4RX1 frame sender for the disabled C6 recovery receiver.
//! No socket implementation, endpoint, credential, trust provider or safe
//! production transport is provided here. Ordinary USB/TLS/MQTT updates
//! cannot use a transient Plan. Receiver authorization remains independent.
use crate::recovery::Sources;
use crab_update::{
    manifest::MAX_MANIFEST,
    preflight::{Rights, Slot},
    recovery::{
        Backup, Evidence, Image, Journal, Layout, Phase, Plan, Proof, Transaction, RECOVERY_BYTES,
    },
};
use std::io::{self, Read, SeekFrom, Write};

pub const HEADER_BYTES: usize = 48;
pub const CHUNK_BYTES: usize = 2048;
pub const MAIN_BYTES: u32 = 0x260000;
const MAGIC: &[u8; 8] = b"TR4RX1\0\0";
const C6_LAYOUT: Layout = Layout {
    main_offset: 0x10000,
    main_bytes: MAIN_BYTES,
    recovery_offset: 0x270000,
    recovery_bytes: RECOVERY_BYTES,
};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// Fresh live recovery report verified by a trusted transport. The report
/// is NOT a frame field or caller-supplied wire assertion. A real transport
/// implementation must authenticate it against trusted device identity and
/// a fresh, session-bound challenge, including exact journal/binding,
/// sequence/generation floor and local rights/maintenance. No such
/// production implementation is supplied by this crate.
pub struct LiveRecovery {
    pub image: Image,
    pub boot_id: u64,
    pub running: Slot,
    pub selected: Slot,
    pub confirmed: bool,
    pub maintenance: bool,
    pub rights: Rights,
    pub verified_backup: Backup,
}
pub struct AuthenticatedRecovery {
    pub board_id: String,
    pub current_journal: Journal,
    pub generation_floor: u64,
    pub proof: Proof<LiveRecovery>,
}

/// The future transport must already have an authorized channel for this
/// specific receiver and must verify the live recovery proof for the SAME
/// stream. Authentication must not produce TR4RX1 frame bytes and cannot
/// trust a report from a separate/stale device. The C receiver expects
/// one frame immediately after connection; authentication/control belongs
/// in a separately designed trusted transport, not this raw format.
pub trait AuthorizedStream: Write {
    fn authenticate_recovery(
        &mut self,
        plan: &Plan,
        expected: &Journal,
    ) -> io::Result<AuthenticatedRecovery>;
    /// Flushes/half-closes only the sending side, so receiver sees clean
    /// EOF immediately after the exact main image. Never append a trailer.
    fn finish_write(&mut self) -> io::Result<()>;
}

/// Transmission completed, NOT proof of receiver success/boot. Recover
/// ambiguous transfer errors by re-authenticating current durable journal,
/// never retry with an old revision or infer that main has not been erased.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameSent {
    pub tx: Transaction,
    pub input_revision: u32,
    pub expected_trial_revision: u32,
}

fn validate_contract(plan: &Plan, journal: &Journal) -> io::Result<u32> {
    if plan.chip() != "esp32c6" || plan.layout() != C6_LAYOUT || !journal.matches(plan) {
        return Err(invalid("wrong C6 verified plan or journal binding"));
    }
    let tx = journal.tx();
    if tx.generation == 0 || tx.id == [0; 16] {
        return Err(invalid("invalid transaction identity"));
    }
    let increments = match journal.phase() {
        Phase::RecoveryReady => 3,
        Phase::MainWriting => 2,
        _ => return Err(denied("receiver phase does not permit main write")),
    };
    let expected = journal
        .revision()
        .checked_add(increments)
        .ok_or_else(|| invalid("receiver revision would overflow"))?;
    let (main, sig) = plan.main_manifest();
    let (recovery, rsig) = plan.recovery_manifest();
    // Exact bytes are private, immutable VerifiedManifest data; no
    // reserialization. C real ESP adapter also requires 16-byte alignment
    // of main length and chunks (2048 is aligned).
    let size = plan.main_image().bytes;
    if main.is_empty()
        || main.len() > MAX_MANIFEST
        || recovery.is_empty()
        || recovery.len() > MAX_MANIFEST
        || sig.len() != 64
        || rsig.len() != 64
        || size == 0
        || size > MAIN_BYTES
        || size & 15 != 0
        || plan.recovery_image().bytes == 0
        || plan.recovery_image().bytes > RECOVERY_BYTES
    {
        return Err(invalid(
            "invalid manifest, signature or ESP main image size",
        ));
    }
    Ok(expected)
}

fn verify_grant(plan: &Plan, journal: &Journal, auth: AuthenticatedRecovery) -> io::Result<()> {
    let live = auth.proof.value;
    if auth.board_id != plan.board_id()
        || auth.current_journal != *journal
        || auth.generation_floor != journal.tx().generation
        || auth.proof.tx != journal.tx()
        || auth.proof.revision != journal.revision()
        || live.image != plan.recovery_image()
        || live.boot_id == 0
        || live.boot_id < journal.boot_id()
        || live.running != Slot::B
        || live.selected != Slot::B
        || !live.confirmed
        || !live.maintenance
        || !live.rights.authenticated
        || !live.rights.core
        || !live.rights.components
        || live.verified_backup != journal.backup()
    {
        return Err(denied("stale or unauthorized authenticated recovery proof"));
    }
    // For first attempt, validate the pure transition too. Do NOT persist
    // MainWriting here: the C provider commits it BEFORE erase and bumps
    // revision exactly once. Retry at MainWriting keeps current revision.
    if journal.phase() == Phase::RecoveryReady {
        journal
            .next(
                plan,
                Proof {
                    tx: journal.tx(),
                    revision: journal.revision(),
                    value: Evidence::MainWriteIntent {
                        image: live.image,
                        boot_id: live.boot_id,
                        running: live.running,
                        selected: live.selected,
                        confirmed: live.confirmed,
                    },
                },
            )
            .map_err(|_| denied("recovery confirmation rejected by coordinator"))?;
    }
    Ok(())
}

fn rewind(sources: &mut Sources<'_>) -> io::Result<()> {
    // Do all three attempts even if one reader cannot seek.
    let main = sources.main.seek(SeekFrom::Start(0));
    let recovery = sources.recovery.seek(SeekFrom::Start(0));
    let backup = sources.backup.seek(SeekFrom::Start(0));
    main?;
    recovery?;
    backup?;
    Ok(())
}

/// Main bytes are copied into a bounded host-owned immutable snapshot
/// before authentication/writing. This avoids TOCTOU if a shared file
/// changes during authentication or while the network transfer executes.
/// Recovery source and external backup are independently checked now but
/// not sent in this frame, and the trusted receiver must verify local
/// durable backup and running recovery again. No credentials in frame.
fn checked_main(plan: &Plan, journal: &Journal, sources: &mut Sources<'_>) -> io::Result<Vec<u8>> {
    rewind(sources)?;
    let checked = (|| {
        let size = usize::try_from(plan.main_image().bytes).map_err(|_| invalid("main size"))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size + 1)
            .map_err(|_| io::Error::other("main snapshot allocation failed"))?;
        (&mut *sources.main)
            .take((size + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() != size {
            return Err(invalid("main payload length differs from signed manifest"));
        }
        plan.verify_images(bytes.as_slice(), &mut *sources.recovery)
            .map_err(|_| invalid("signed image digest or size mismatch"))?;
        journal
            .backup()
            .verify(&mut *sources.backup)
            .map_err(|_| invalid("durable module backup digest or size mismatch"))?;
        Ok(bytes)
    })();
    let reset = rewind(sources);
    let bytes = checked?;
    reset?;
    Ok(bytes)
}

/// Send one exact TR4RX1 frame only after validating all local sources and
/// obtaining a fresh authenticated same-stream recovery proof. No public raw
/// frame builder that bypasses these checks. Any write/flush/half-close error
/// leaves outcome unknown; the caller must discard that stream and query
/// durable receiver state again. No success is inferred from clean EOF.
pub fn send(
    stream: &mut impl AuthorizedStream,
    plan: &Plan,
    journal: &Journal,
    sources: &mut Sources<'_>,
) -> io::Result<FrameSent> {
    send_with_progress(stream, plan, journal, sources, &mut |_| {})
}

/// Reports payload bytes written to the authenticated stream, never flash commits.
pub fn send_with_progress(
    stream: &mut impl AuthorizedStream,
    plan: &Plan,
    journal: &Journal,
    sources: &mut Sources<'_>,
    progress: &mut dyn FnMut(usize),
) -> io::Result<FrameSent> {
    let expected_trial_revision = validate_contract(plan, journal)?;
    let main_image = checked_main(plan, journal, sources)?;
    let grant = stream.authenticate_recovery(plan, journal)?;
    verify_grant(plan, journal, grant)?;
    let (main, ms) = plan.main_manifest();
    let (recovery, rs) = plan.recovery_manifest();
    let tx = journal.tx();
    let mut h = [0; HEADER_BYTES];
    h[..8].copy_from_slice(MAGIC);
    h[8..12].copy_from_slice(&(main.len() as u32).to_le_bytes());
    h[12..16].copy_from_slice(&(recovery.len() as u32).to_le_bytes());
    h[16..20].copy_from_slice(&plan.main_image().bytes.to_le_bytes());
    h[20..28].copy_from_slice(&tx.generation.to_le_bytes());
    h[28..44].copy_from_slice(&tx.id);
    h[44..48].copy_from_slice(&journal.revision().to_le_bytes());
    // write_all handles legal partial writes and Interrupted. Send no
    // clean half-close on a write/flush failure.
    for block in [&h[..], main, ms, recovery, rs] {
        for chunk in block.chunks(CHUNK_BYTES) {
            stream.write_all(chunk)?;
        }
    }
    let mut sent = 0;
    progress(0);
    for chunk in main_image.chunks(CHUNK_BYTES) {
        stream.write_all(chunk)?;
        sent += chunk.len();
        progress(sent);
    }
    stream.flush()?;
    stream.finish_write()?;
    Ok(FrameSent {
        tx,
        input_revision: journal.revision(),
        expected_trial_revision,
    })
}
