//! Host orchestration for transient recovery. The backend is deliberately a
//! trusted interface: no real device transport/bootloader is implemented yet.
use crab_update::{
    preflight::{Inventory, Rights},
    recovery::{Backup, Evidence, Journal, Layout, Phase, Plan, Proof, SignedPackage, Transaction},
};
use p256::ecdsa::VerifyingKey;
use std::io::{self, Read, Seek, SeekFrom};

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Separate trust roles and independently verified manifests. The caller must
/// obtain both keys from its configured trust store, not from either payload.
pub fn authorize(
    inv: &Inventory,
    rights: Rights,
    layout: Layout,
    main: (&[u8], &[u8], &str, &VerifyingKey),
    recovery: (&[u8], &[u8], &str, &VerifyingKey),
) -> io::Result<Plan> {
    Plan::authorize(
        inv,
        rights,
        layout,
        SignedPackage {
            manifest: main.0,
            signature: main.1,
            key_id: main.2,
            key: main.3,
        },
        SignedPackage {
            manifest: recovery.0,
            signature: recovery.1,
            key_id: recovery.2,
            key: recovery.3,
        },
    )
    .map_err(invalid)
}

pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

pub struct Sources<'a> {
    pub main: &'a mut dyn ReadSeek,
    pub recovery: &'a mut dyn ReadSeek,
    pub backup: &'a mut dyn ReadSeek,
}
impl Sources<'_> {
    fn verify(&mut self, plan: &Plan, backup: Backup) -> io::Result<()> {
        self.main.seek(SeekFrom::Start(0))?;
        self.recovery.seek(SeekFrom::Start(0))?;
        self.backup.seek(SeekFrom::Start(0))?;
        let verified = plan
            .verify_images(&mut *self.main, &mut *self.recovery)
            .and_then(|_| backup.verify(&mut *self.backup));
        self.main.seek(SeekFrom::Start(0))?;
        self.recovery.seek(SeekFrom::Start(0))?;
        self.backup.seek(SeekFrom::Start(0))?;
        verified.map_err(invalid)
    }
}

/// The only legal side effect to request at each durable phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    VerifyBackupDurable,
    ReserveRecoveryExclusive,
    WriteAndVerifyRecovery,
    BootAndConfirmRecovery,
    VerifyLiveRecovery,
    WriteAndVerifyMain,
    PrepareMainTrial,
    BootAndConfirmMainOrRecovery,
    CommitBootHandoff,
    ReserveRestoreExclusive,
    RestoreAndVerifyModules,
    CancelBeforeReservation,
    CommitOldMainHandoff,
}
impl Operation {
    fn for_phase(phase: Phase) -> Option<Self> {
        use Phase as P;
        Some(match phase {
            P::Prepared => Self::VerifyBackupDurable,
            P::BackupDurable => Self::ReserveRecoveryExclusive,
            P::RecoveryOwned => Self::WriteAndVerifyRecovery,
            P::RecoveryStaged => Self::BootAndConfirmRecovery,
            P::RecoveryReady => Self::VerifyLiveRecovery,
            P::MainWriting => Self::WriteAndVerifyMain,
            P::MainStaged => Self::PrepareMainTrial,
            P::MainTrial => Self::BootAndConfirmMainOrRecovery,
            P::MainConfirmed => Self::CommitBootHandoff,
            P::Handoff | P::AbortHandoff => Self::ReserveRestoreExclusive,
            P::Restoring | P::AbortRestoring => Self::RestoreAndVerifyModules,
            P::Complete | P::Aborted => return None,
        })
    }
}

/// Trusted implementation contract:
/// - journal independent of ota_0/ota_1; durable atomic compare-and-swap and
///   persistent generation floor, reject new begin if an existing tx is active;
/// - rights rechecked for every destructive operation, authenticated fresh
///   device boot reports bound to current tx/revision and monotonic boot IDs;
/// - all effects idempotent after interruption, only verified recovery runs
///   MainWriting; reject if recovery not live/bootable, even on resume;
/// - backup readback from independent durable store plus exact quiesced
///   module snapshot identity, persisted device configuration and retain values;
/// - no app/data owner overlap: reserve ota_1 only after backup, never erase
///   recovery before healthy main + durable boot guard removing ota_1 from boot;
/// - RestoreAndVerifyModules keeps data inaccessible until final CAS complete,
///   recommits idempotently from external backup after partial restore.
///
/// Backend must independently verify signed manifests from Plan before writing,
/// check physical target/size and actual flash readback; host SHA is not trust.
pub trait Backend {
    fn journal(&mut self) -> io::Result<Option<Journal>>;
    fn generation_floor(&mut self) -> io::Result<u64>;
    fn begin(&mut self, next: &Journal) -> io::Result<()>;
    fn compare_and_swap(&mut self, expected: &Journal, next: &Journal) -> io::Result<()>;
    fn execute(
        &mut self,
        journal: &Journal,
        plan: &Plan,
        operation: Operation,
        sources: &mut Sources<'_>,
    ) -> io::Result<Proof<Evidence>>;
}

/// Validate ALL source bytes before creating a durable intent. Backend
/// independently compares supplied backup to its quiesced device snapshot.
pub fn start(
    backend: &mut impl Backend,
    plan: &Plan,
    tx: Transaction,
    backup: Backup,
    sources: &mut Sources<'_>,
) -> io::Result<Journal> {
    sources.verify(plan, backup)?;
    if backend
        .journal()?
        .is_some_and(|j| !matches!(j.phase(), Phase::Complete | Phase::Aborted))
    {
        return Err(invalid("transaction already active"));
    }
    let next = Journal::begin(plan, tx, backend.generation_floor()?, backup).map_err(invalid)?;
    backend.begin(&next)?;
    Ok(next)
}

/// A single resumable step. After an ambiguous error, re-read journal then
/// retry; backend must tolerate cut after a side effect but before CAS.
pub fn step(
    backend: &mut impl Backend,
    plan: &Plan,
    sources: &mut Sources<'_>,
) -> io::Result<Journal> {
    let current = backend
        .journal()?
        .ok_or_else(|| invalid("missing durable journal"))?;
    if !current.matches(plan) || current.tx().generation != backend.generation_floor()? {
        return Err(invalid("stale transaction or wrong verified plan"));
    }
    let Some(operation) = Operation::for_phase(current.phase()) else {
        return Ok(current);
    };
    // Source files can disappear or be mutated during reconnect; fail closed
    // before every side effect. Receiver checks exact streamed bytes too.
    if matches!(current.phase(), Phase::AbortHandoff | Phase::AbortRestoring) {
        sources.backup.seek(SeekFrom::Start(0))?;
        current
            .backup()
            .verify(&mut *sources.backup)
            .map_err(invalid)?;
        sources.backup.seek(SeekFrom::Start(0))?;
    } else {
        sources.verify(plan, current.backup())?;
    }
    let proof = backend.execute(&current, plan, operation, sources)?;
    let next = current.next(plan, proof).map_err(invalid)?;
    backend.compare_and_swap(&current, &next)?;
    Ok(next)
}

/// Cancel only before the irreversible MainWriting intent. Old main boot
/// selection/guard must be independently proven; after this point only
/// recovery-driven repair/retry is possible.
pub fn cancel(
    backend: &mut impl Backend,
    plan: &Plan,
    sources: &mut Sources<'_>,
) -> io::Result<Journal> {
    let current = backend
        .journal()?
        .ok_or_else(|| invalid("missing durable journal"))?;
    if !current.matches(plan) || current.tx().generation != backend.generation_floor()? {
        return Err(invalid("stale transaction or wrong verified plan"));
    }
    let operation = match current.phase() {
        Phase::Prepared => Operation::CancelBeforeReservation,
        Phase::BackupDurable
        | Phase::RecoveryOwned
        | Phase::RecoveryStaged
        | Phase::RecoveryReady => {
            sources.backup.seek(SeekFrom::Start(0))?;
            current
                .backup()
                .verify(&mut *sources.backup)
                .map_err(invalid)?;
            sources.backup.seek(SeekFrom::Start(0))?;
            Operation::CommitOldMainHandoff
        }
        _ => return Err(invalid("cannot cancel after main write intent")),
    };
    let proof = backend.execute(&current, plan, operation, sources)?;
    let next = current.next(plan, proof).map_err(invalid)?;
    backend.compare_and_swap(&current, &next)?;
    Ok(next)
}
