//! Actual board-side live update through BackupDurable. Not started by default:
//! the production Recovery/restore continuation must be installed before a
//! normal scan may ever consume a verified offer. The code below has no
//! synthetic keys, accepts only the captured verified boot context and real
//! scan-side quiescence, and never writes an application or logic extent.
#![allow(dead_code)]
use super::pending_restore::{RestoreSession, RouteLink};
use super::*;
use crate::board::{devices, net, ota_admission::QuiescedUpdate, ota_tls::SdkTls};
use crab_master_rs::storage::{
    extents::{archive::Sink, ExtentStorage, Layout},
    Flash,
};
use crab_update::{
    archive_wire::{ArchiveStream, Upload},
    control::{self, wire, AuthenticatedDevice, DeviceSigningKey, Operation, Purpose, Request},
    lease_receipt::{verify_fresh, VerifyingKey},
    live_admission::{CurrentContext, OfferTrust},
    live_control::{negotiate, NextSession, PendingLive},
    local_completion::{image_identity, verify_local},
    next_transaction::{CompactOffer, NextIntent},
    preflight::{Rights, Slot},
    recovery::{Backup, Evidence, Image},
    recovery_journal::PROGRAM_BYTES,
};
use std::{io::Write, rc::Rc};
use std::sync::atomic::{AtomicU8, Ordering};

// USB only schedules work. Authentication and signed Next remain mandatory.
static REQUEST: AtomicU8 = AtomicU8::new(0);
#[optimize(size)]
pub(super) fn usb_request(line: &str) -> bool {
    let action = match line {
        "ota-probe" => 1,
        "ota-start" => 2,
        _ => return false,
    };
    if super::clock_ms().is_none() || !net::link_ready() {
        println!("err ota link or trusted time unavailable");
    } else if REQUEST.compare_exchange(0, action, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        println!("ok");
    } else {
        println!("err ota busy");
    }
    true
}

#[optimize(size)]
fn probe(boot: &BootContext) -> Result<(), Err> {
    let mut tls = SdkTls::connect_provisioned(&boot.provision).map_err(|_| Err::Io)?;
    tls.write_all(b"TR4PSEL1").map_err(|_| Err::Io)?;
    respond_probe(boot, &mut tls)?;
    use crab_update::archive_wire::ArchiveStream;
    tls.finish_write().map_err(|_| Err::Io)
}

#[optimize(size)]
fn respond_probe(boot: &BootContext, tls: &mut SdkTls) -> Result<(), Err> {
    use crab_update::transient_probe::{self, Measurement};
    use std::io::Write;
    let parts = Parts::discover()?;
    parts.current_main()?;
    verify_bootloader(boot.provision.bootloader_bytes, boot.provision.bootloader_sha256)?;
    let main_sha256 = parts.main_hash(boot.image_bytes as usize)?;
    if main_sha256 != boot.observation.sha256 {
        return Err(Err::Integrity);
    }
    let challenge = transient_probe::read_challenge(tls).map_err(|_| Err::Denied)?;
    let tx = boot.journal.tx();
    // The exact raw table and rollback-capable bootloader are pinned by
    // discover/verify_bootloader. current_main checks the physical valid
    // otadata record, and this context exists only for signed Complete.
    let measurement = Measurement {
        board_hash: transient_probe::board_hash(&boot.provision.board_id()),
        main_sha256,
        table_sha256: TABLE_SHA,
        bootloader_sha256: boot.provision.bootloader_sha256,
        transaction_generation: tx.generation,
        transaction_id: tx.id,
        validated_rollback: true,
        flash_encrypted: unsafe { esp_flash_encryption_enabled() },
        confirmed: true,
        transaction_active: false,
    };
    tls.write_all(&measurement.sign(challenge, &Keys::open(&boot.provision)?.device))
        .map_err(|_| Err::Io)?;
    Ok(())
}

#[optimize(size)]
fn logic(boot: &BootContext) -> Result<(), Err> {
    let mut tls = SdkTls::connect_provisioned(&boot.provision).map_err(|_| Err::Io)?;
    tls.write_all(b"TR4LSEL1").map_err(|_| Err::Io)?;
    respond_probe(boot, &mut tls)?;
    super::super::netcmd::secure_serve(&mut tls);
    Ok(())
}
extern "C" {
    fn esp_flash_encryption_enabled() -> bool;
}

/// The enrolled mTLS peer can schedule work, but cannot bypass the signed
/// Current/Next verification. This is a bounded, outbound-only wakeup.
#[optimize(size)]
fn poll(boot: &BootContext) -> Result<u8, Err> {
    use std::io::Read;
    let challenge = nonce()?;
    let mut tls = SdkTls::connect_provisioned(&boot.provision).map_err(|_| Err::Io)?;
    tls.write_all(b"TR4POLL1").map_err(|_| Err::Io)?;
    tls.write_all(&Sha256::digest(boot.provision.board_id().as_bytes())).map_err(|_| Err::Io)?;
    tls.write_all(&challenge).map_err(|_| Err::Io)?;
    let mut reply = [0; 41];
    tls.read_exact(&mut reply).map_err(|_| Err::Io)?;
    if &reply[..8] != b"TR4ACT1\0" || reply[8..40] != challenge || reply[40] > 3 {
        return Err(Err::Denied);
    }
    Ok(reply[40])
}

pub(super) struct Keys {
    pub(super) authority: VerifyingKey,
    pub(super) release: VerifyingKey,
    pub(super) recovery: VerifyingKey,
    pub(super) device: DeviceSigningKey,
}
#[optimize(size)]
fn rights() -> Rights {
    Rights {
        authenticated: true,
        core: true,
        components: true,
    }
}
impl Keys {
    #[optimize(size)]
    pub(super) fn open(p: &Provision) -> Result<Self, Err> {
        let verify = |b: &[u8]| VerifyingKey::from_sec1_bytes(b).map_err(|_| Err::Denied);
        p.validate().map_err(|_| Err::Denied)?;
        Ok(Self {
            authority: verify(&p.authority)?,
            release: verify(&p.release)?,
            recovery: verify(&p.recovery)?,
            device: DeviceSigningKey::from_slice(&p.device_signing).map_err(|_| Err::Denied)?,
        })
    }
    #[optimize(size)]
    fn trust(&self) -> OfferTrust<'_> {
        OfferTrust {
            authority: &self.authority,
            release: &self.release,
            recovery: &self.recovery,
            device: self.device.verifying_key(),
            rights: rights(),
        }
    }
}
#[optimize(size)]
pub(super) fn nonce() -> Result<[u8; 32], Err> {
    // Connected Wi-Fi TLS ensures an active entropy source; do not generate
    // control challenges or sign a report if the link is not ready.
    if !net::link_ready() {
        return Err(Err::Io);
    }
    let mut b = [0; 32];
    unsafe { s::esp_fill_random(b.as_mut_ptr().cast(), b.len()) };
    if b == [0; 32] {
        return Err(Err::Integrity);
    }
    Ok(b)
}
impl BootContext {
    #[optimize(size)]
    fn negotiate(&self) -> Result<PendingLive<SdkTls>, Err> {
        let keys = Keys::open(&self.provision)?;
        let board = self.provision.board_id();
        let ctx = CurrentContext {
            board: &board,
            journal: &self.journal,
            local: &self.local,
            target: self.target,
            observation: self.observation,
            actual_image_bytes: self.image_bytes,
            recovery_header: &self.header,
        };
        negotiate(ctx, keys.trust(), &keys.device, nonce()?, nonce()?, || {
            SdkTls::connect_provisioned(&self.provision)
        })
        .map_err(|_| Err::Denied)
    }
}

/// Only journal slots are writable here. Fresh signed host CAS must be
/// validated by the caller before publishing the local NVS mirror.
#[optimize(size)]
fn successor(old: Anchor, next: Anchor) -> bool {
    match (old, next) {
        (
            Anchor::Committed {
                slot: a,
                generation: g,
                revision: r,
                ..
            },
            Anchor::Committed {
                slot: b,
                generation: h,
                revision: s,
                ..
            },
        ) => {
            a != b
                && ((g == h && r.checked_add(1) == Some(s))
                    || (g.checked_add(1) == Some(h) && s == 0))
        }
        _ => false,
    }
}
#[optimize(size)]
fn encode_anchor(a: Anchor) -> Result<[u8; ANCHOR_BYTES], Err> {
    let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = a
    else {
        return Err(Err::State);
    };
    if generation == 0 {
        return Err(Err::State);
    }
    let mut b = [0; ANCHOR_BYTES];
    b[..4].copy_from_slice(b"CTA1");
    b[4] = match slot {
        RecordSlot::A => 1,
        RecordSlot::B => 2,
    };
    b[8..16].copy_from_slice(&generation.to_le_bytes());
    b[16..20].copy_from_slice(&revision.to_le_bytes());
    b[20..52].copy_from_slice(&sha256);
    let crc = crc32fast::hash(&b[..52]);
    b[52..].copy_from_slice(&crc.to_le_bytes());
    Ok(b)
}
#[optimize(size)]
pub(super) fn write_inactive(
    parts: &Parts,
    old: Anchor,
    next: Anchor,
    j: &Journal,
) -> Result<(), Err> {
    if mirror_load()? != old || !successor(old, next) {
        return Err(Err::State);
    }
    let Anchor::Committed { slot, .. } = next else {
        return Err(Err::State);
    };
    let b = crab_update::recovery_journal::encode_anchored_record(j, next).ok_or(Err::Integrity)?;
    let part = parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }];
    if part.size() != RECORD_BYTES {
        return Err(Err::Layout);
    }
    ok(unsafe { s::esp_partition_erase_range(part.0, 0, RECORD_BYTES) })?;
    let mut readback = Box::new([0; RECORD_BYTES]);
    part.read(0, readback.as_mut_slice(), 0)?;
    if readback.iter().any(|b| *b != 0xff) {
        return Err(Err::Integrity);
    }
    for (i, c) in b.chunks_exact(PROGRAM_BYTES).enumerate() {
        if c.iter().any(|v| *v != 0xff) {
            ok(unsafe {
                s::esp_partition_write(part.0, i * PROGRAM_BYTES, c.as_ptr().cast(), c.len())
            })?;
        }
    }
    part.read(0, readback.as_mut_slice(), 0)?;
    if readback.as_slice() != b
        || crab_update::recovery_journal::decode_anchored_record(&readback, next).as_ref()
            != Some(j)
    {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[optimize(size)]
pub(super) fn publish_verified(old: Anchor, next: Anchor) -> Result<(), Err> {
    if mirror_load()? != old || !successor(old, next) {
        return Err(Err::State);
    }
    let b = encode_anchor(next)?;
    let h = nvs_open(true)?;
    ok(unsafe { s::nvs_set_blob(h.0, c"anchor".as_ptr(), b.as_ptr().cast(), b.len()) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    if mirror_load()? != next {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[optimize(size)]
fn persist_offer(offer: &CompactOffer, old: &Journal, board:&str, keys:&Keys) -> Result<(), Err> {
    no_outstanding_offer(old)?;
    let mut bytes = Vec::with_capacity(416);
    offer.write_to(&mut bytes).map_err(|_| Err::Integrity)?;
    if bytes.len() != 416 {
        return Err(Err::Integrity);
    }
    // Route and signed offer are one atomic NVS blob. Old 416-byte LAN
    // offers remain readable; a 560-byte MQTT offer must verify its route.
    if let Some(session)=crate::board::ota_tls::MqttRouteGuard::session(){
        let route=crab_update::mqtt_stream::seal_route(crab_update::transient_probe::board_hash(board),offer.transaction,Some(session),&keys.device).map_err(|_|Err::Integrity)?;
        bytes.extend_from_slice(&route);
    }
    let h = nvs_open(true)?;
    ok(unsafe {
        s::nvs_set_blob(
            h.0,
            c"next_plan".as_ptr(),
            bytes.as_ptr().cast(),
            bytes.len(),
        )
    })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    let h = nvs_open(false)?;
    let mut out = vec![0;bytes.len()];
    let mut len = out.len();
    ok(unsafe {
        s::nvs_get_blob(
            h.0,
            c"next_plan".as_ptr(),
            out.as_mut_ptr().cast(),
            &mut len,
        )
    })?;
    if len != out.len() || out.as_slice() != bytes {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[derive(Clone)]
struct ReadPermit(Rc<RuntimePermit>);
impl Authority for ReadPermit {
    #[optimize(size)]
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        access == Access::Read && self.0.allows(stamp, address, len, access)
    }
}
struct ReadNor {
    part: Part,
    region: Region,
    permit: ReadPermit,
}
impl Flash for ReadNor {
    #[optimize(size)]
    fn size(&self) -> usize {
        self.part.size()
    }
    #[optimize(size)]
    fn read(&self, at: usize, buf: &mut [u8]) -> bool {
        self.permit.allows(
            self.permit.0.stamp,
            Address {
                region: self.region,
                offset: at,
            },
            buf.len(),
            Access::Read,
        ) && self
            .part
            .read(
                at,
                buf,
                if self.region == Region::Leased {
                    SECTOR
                } else {
                    0
                },
            )
            .is_ok()
    }
    #[optimize(size)]
    fn write(&mut self, _: usize, _: &[u8]) -> bool {
        false
    }
    #[optimize(size)]
    fn erase(&mut self, _: usize, _: usize) -> bool {
        false
    }
}
type Snapshot = ExtentStorage<ReadNor, ReadNor, ReadPermit>;
#[optimize(size)]
fn read_store(
    parts: &Parts,
    lease: Lease,
    j: &Journal,
    boot: u64,
    role: Role,
) -> Result<Snapshot, Err> {
    let stamp = Stamp {
        generation: j.tx().generation,
        transaction: j.tx().id,
        revision: j.revision(),
        boot_id: boot,
        role,
    };
    let p = ReadPermit(Rc::new(RuntimePermit {
        lease,
        journal: j.clone(),
        stamp,
    }));
    ExtentStorage::open(
        ReadNor {
            part: parts.all[8],
            region: Region::Permanent,
            permit: p.clone(),
        },
        Some(ReadNor {
            part: parts.all[3],
            region: Region::Leased,
            permit: p.clone(),
        }),
        p,
        stamp,
        Layout::transient4("esp32c6").ok_or(Err::Layout)?,
    )
    .map_err(|_| Err::Integrity)
}
struct HashSink(Sha256);
impl Sink for HashSink {
    #[optimize(size)]
    fn write_all(&mut self, b: &[u8]) -> bool {
        self.0.update(b);
        true
    }
}
#[optimize(size)]
pub(super) fn measure<P: Flash, L: Flash, A: Authority>(
    store: &ExtentStorage<P, L, A>,
) -> Result<Backup, Err> {
    let mut hash = HashSink(Sha256::new());
    let n = store.write_archive(&mut hash).map_err(|_| Err::Integrity)?;
    Ok(Backup {
        bytes: u32::try_from(n).map_err(|_| Err::Bounds)?,
        sha256: hash.0.finalize().into(),
    })
}
#[optimize(size)]
pub(super) fn attest(
    stream: &mut SdkTls,
    req: Request,
    image: Image,
    keys: &Keys,
    prepared: Option<control::Prepared>,
) -> Result<(), Err> {
    let (challenge, next) = wire::read_challenge(stream).map_err(|_| Err::Io)?;
    if next {
        return Err(Err::Denied);
    }
    let mut report = AuthenticatedDevice {
        request: req,
        device_key_hash: [0; 32],
        signature: [0; 64],
        image,
        running: Slot::A,
        selected: Slot::A,
        confirmed: true,
        maintenance: true,
        rights: rights(),
        prepared,
    };
    control::sign_report(&mut report, challenge, &keys.device).map_err(|_| Err::Denied)?;
    wire::send_report(stream, &report, challenge, None).map_err(|_| Err::Io)
}
#[optimize(size)]
pub(super) fn link(guard: &QuiescedUpdate) -> Result<(), Err> {
    if !guard.management.active(devices::uptime_ms() as u32) || !net::link_ready() {
        return Err(Err::Io);
    }
    Ok(())
}
/// Success retains the exclusive physical lock, actual drained maintenance
/// guard, and exact signed plan/state for the recovery continuation. No
/// application bytes have been touched; a dropped owner cannot resume scan.
struct BackupDurable {
    boot: BootContext,
    guard: QuiescedUpdate,
    journal: Journal,
    anchor: Anchor,
    _lock: MutexGuard<'static, ()>,
}
#[optimize(size)]
#[inline(never)]
fn prepare_backup(
    boot: BootContext,
    guard: QuiescedUpdate,
    session: NextSession<SdkTls>,
) -> Result<BackupDurable, Err> {
    link(&guard)?;
    if guard.old_anchor != boot.local.checkpoint.anchor
        || guard.boot_id != boot.observation.boot_id
        || guard.transaction != session.offer().transaction
        || session.request().anchor != guard.old_anchor
        || session.request().boot_id != guard.boot_id
    {
        return Err(Err::Denied);
    }
    // The scan's storage permit owns LOCK. Only actual successful revoke
    // drops the previous owner. Never wait for or bypass a live map.
    let lock = LOCK.try_lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    parts.current_main()?;
    verify_bootloader(
        boot.provision.bootloader_bytes,
        boot.provision.bootloader_sha256,
    )?;
    if read_local()?.as_ref() != Some(&boot.local)
        || mirror_load()? != guard.old_anchor
        || parts.header()? != boot.header
    {
        return Err(Err::Integrity);
    }
    // Re-read the actual currently anchored journal after map revocation,
    // not only the cached boot context or the NVS pointer.
    let Anchor::Committed { slot, .. } = guard.old_anchor else {
        return Err(Err::State);
    };
    let mut raw = Box::new([0; RECORD_BYTES]);
    parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }]
    .read(0, raw.as_mut_slice(), 0)?;
    if crab_update::recovery_journal::decode_anchored_record(&raw, guard.old_anchor).as_ref()
        != Some(&boot.journal)
    {
        return Err(Err::Integrity);
    }
    drop(raw);
    let keys = Keys::open(&boot.provision)?;
    let board = boot.provision.board_id();
    let (image, seq, epoch) =
        image_identity(&boot.local.receipt, &keys.authority).map_err(|_| Err::Denied)?;
    let mut obs = boot.observation;
    obs.sha256 = parts.main_hash(boot.image_bytes as usize)?;
    let mut target = boot.target;
    target.outputs_inhibited = true;
    let lease = verify_local(
        &boot.local.receipt,
        &keys.authority,
        &board,
        &boot.journal,
        boot.local.checkpoint,
        target,
        obs,
        boot.image_bytes,
        &boot.header,
    )
    .map_err(|_| Err::Denied)?;
    let store = read_store(&parts, lease, &boot.journal, guard.boot_id, Role::Storage)?;
    let backup = measure(&store)?;
    drop(store);
    link(&guard)?;
    let (intent, j) = NextIntent::prepare(
        &boot.journal,
        guard.old_anchor,
        &board,
        image,
        seq,
        epoch,
        &guard.plan,
        guard.transaction,
        backup,
    )
    .map_err(|_| Err::Denied)?;
    // Commit the nonsecret seed before recording the outstanding offer.
    // A cut before the offer leaves old Complete safe; a cut afterwards
    // never loses the configuration binding needed for pending resume.
    persist_handoff(&guard, &j, image, seq, epoch)?;
    persist_offer(session.offer(), &boot.journal,&board,&keys)?;
    #[cfg(feature = "transient4-production-runtime-test")]
    test_cut(1);
    write_inactive(&parts, guard.old_anchor, intent.prepared_anchor, &j)?;
    session
        .commit_prepared(intent, &keys.device)
        .map_err(|_| Err::Denied)?;
    #[cfg(feature = "transient4-production-runtime-test")]
    test_cut(2);
    publish_verified(guard.old_anchor, intent.prepared_anchor)?;
    #[cfg(feature = "transient4-production-runtime-test")]
    test_cut(3);
    let route = RestoreSession {
        provision: &boot.provision,
        keys: &keys,
        link: RouteLink::Live(&guard),
        plan: &guard.plan,
        boot: guard.boot_id,
        board: &board,
        image,
    };
    let (next, anchor) = complete_snapshot(
        &parts,
        &route,
        &j,
        intent.prepared_anchor,
        target,
        obs,
        &boot.header,
    )?;
    Ok(BackupDurable {
        boot,
        guard,
        journal: next,
        anchor,
        _lock: lock,
    })
}

/// Recover an offer persisted before the initial authority CAS. Caller holds
/// the exclusive lock; no unverified rollback or replacement package.
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(super) fn retry_prepared(
    parts: &Parts,
    session: &RestoreSession<'_>,
    j: &Journal,
    a: Anchor,
    old: &crab_update::local_completion::LocalRecord,
    offer: &CompactOffer,
    target: Target,
    mut obs: MainObservation,
    header: &[u8],
) -> Result<(Journal, Anchor), Err> {
    use crab_update::local_completion::{LocalCheckpoint, RECEIPT_BYTES};
    // Only a positively verified old Completion allows retrying Next.
    let (req, mut stream) =
        session.exchange(j, a, Operation::Current, Purpose::Completion, None)?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let receipt: [u8; RECEIPT_BYTES] = wire::read_result(&mut stream, RECEIPT_BYTES)
        .map_err(|_| Err::Io)?
        .try_into()
        .map_err(|_| Err::Integrity)?;
    drop(stream);
    let mut expected = req.payload().map_err(|_| Err::Integrity)?;
    expected[..8].copy_from_slice(b"TR4CMP1\0");
    if receipt[..expected.len()] != expected {
        return Err(Err::Denied);
    }
    let cp = LocalCheckpoint {
        anchor: a,
        receipt_sha256: Sha256::digest(receipt).into(),
        boot_floor: session.boot,
    };
    // The previously installed receipt must also bind this exact old image.
    obs.boot_id = old.checkpoint.boot_floor;
    verify_local(
        &old.receipt,
        &session.keys.authority,
        session.board,
        j,
        old.checkpoint,
        target,
        obs,
        session.image.bytes,
        header,
    )
    .map_err(|_| Err::Denied)?;
    obs.boot_id = session.boot;
    let lease = verify_local(
        &receipt,
        &session.keys.authority,
        session.board,
        j,
        cp,
        target,
        obs,
        session.image.bytes,
        header,
    )
    .map_err(|_| Err::Denied)?;
    let store = read_store(parts, lease, j, session.boot, Role::Storage)?;
    let backup = measure(&store)?;
    drop(store);
    let (intent, next) = NextIntent::prepare(
        j,
        a,
        session.board,
        session.image,
        obs.sequence,
        obs.security_epoch,
        session.plan,
        offer.transaction,
        backup,
    )
    .map_err(|_| Err::Denied)?;
    // If a valid inactive proposal survived, the snapshot must be exactly
    // the same. Never replace a measured candidate on a retry.
    if let Some((candidate, existing)) =
        super::pending_restore::pending_candidate(parts, session.plan)?
    {
        if candidate != intent.prepared_anchor || existing != next {
            return Err(Err::Integrity);
        }
    }
    let next_req = session.req(j, a, Operation::Current)?;
    let mut stream = session.connect()?;
    wire::send_route(&mut stream, Purpose::Next, next_req).map_err(|_| Err::Io)?;
    let remote = CompactOffer::read_from(&mut stream).map_err(|_| Err::Io)?;
    if remote.transaction != offer.transaction || remote.packages != offer.packages {
        return Err(Err::Denied);
    }
    write_inactive(parts, a, intent.prepared_anchor, &next)?;
    crab_update::live_control::commit_exact_retry(
        stream,
        next_req,
        remote,
        intent,
        session.image,
        &session.keys.authority,
        &session.keys.device,
        rights(),
    )
    .map_err(|_| Err::Denied)?;
    publish_verified(a, intent.prepared_anchor)?;
    Ok((next, intent.prepared_anchor))
}

/// A pending Prepared boot may re-measure and resend exactly the same CRBS.
/// The snapshot lease is read-only and the host verifies the durable archive
/// before accepting the authenticated BackupDurable CAS.
#[optimize(size)]
#[allow(clippy::too_many_arguments)]
pub(super) fn complete_snapshot(
    parts: &Parts,
    session: &RestoreSession<'_>,
    j: &Journal,
    anchor: Anchor,
    target: Target,
    mut obs: MainObservation,
    header: &[u8],
) -> Result<(Journal, Anchor), Err> {
    if j.phase() != crab_update::recovery::Phase::Prepared {
        return Err(Err::State);
    }
    let (req, grant) = session.grant(j, anchor, Operation::Current)?;
    obs.tx = j.tx();
    obs.revision = j.revision();
    obs.boot_id = session.boot;
    let lease = verify_fresh(
        &grant,
        &session.keys.authority,
        session.plan,
        j,
        anchor,
        session.boot,
        req.nonce,
    )
    .map_err(|_| Err::Denied)?
    .open_lease(anchor, session.plan, j, target, obs, header)
    .map_err(|_| Err::Denied)?
    .into_lease();
    let store = read_store(parts, lease, j, session.boot, Role::Snapshot)?;
    let backup = j.backup();
    if measure(&store)? != backup {
        return Err(Err::Integrity);
    }
    let (req, stream) = session.exchange(j, anchor, Operation::Current, Purpose::Archive, None)?;
    struct ArchiveSink(Upload<SdkTls>);
    impl Sink for ArchiveSink {
        #[optimize(size)]
        fn write_all(&mut self, b: &[u8]) -> bool {
            self.0.write_all(b).is_ok()
        }
    }
    let mut sink = ArchiveSink(
        Upload::begin(stream, &req.payload().map_err(|_| Err::Integrity)?, backup)
            .map_err(|_| Err::Io)?,
    );
    if store.write_archive(&mut sink).map_err(|_| Err::Integrity)? != backup.bytes as usize {
        return Err(Err::Integrity);
    }
    sink.0.finish().map_err(|_| Err::Io)?;
    drop(store);
    session.advance(
        parts,
        j,
        anchor,
        Operation::BackupDurable,
        Evidence::BackupDurable(backup),
    )
}

/// Recovery handoff uses only existing dedicated enrollment and a nonsecret
/// 300-byte record. The temporary firmware independently reads the real
/// provision, signed plan/authority and verified exact physical geometry.
#[optimize(size)]
fn persist_handoff(
    guard: &QuiescedUpdate,
    journal: &Journal,
    image: Image,
    sequence: u64,
    epoch: u32,
) -> Result<(), Err> {
    use crab_update::recovery_handoff::RecoveryHandoff;
    link(guard)?;
    let clock = super::clock_ms().ok_or(Err::State)? / 1000;
    let saved = crate::board::recovery_config::saved_config_digest().map_err(|_| Err::Integrity)?;
    let handoff = RecoveryHandoff {
        transaction: journal.tx(),
        binding: journal.binding(),
        boot_floor: guard.boot_id,
        clock_floor: clock,
        old_sequence: sequence,
        old_epoch: epoch,
        old: image,
        main: guard.plan.main_image(),
        recovery: guard.plan.recovery_image(),
        config_sha256: saved,
        // Actual old running binary was independently measured. The release
        // package service uses this same firmware version as its base version.
        old_version: env!("CARGO_PKG_VERSION").into(),
    };
    if !matches!(
        journal.phase(),
        crab_update::recovery::Phase::Prepared
            | crab_update::recovery::Phase::BackupDurable
            | crab_update::recovery::Phase::RecoveryOwned
            | crab_update::recovery::Phase::RecoveryStaged
    ) {
        return Err(Err::State);
    }
    handoff
        .matches(journal, &guard.plan)
        .map_err(|_| Err::Denied)?;
    let b = handoff.encode().map_err(|_| Err::Integrity)?;
    let mut handle = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"ota_ctrl".as_ptr(),
            s::nvs_open_mode_t_NVS_READWRITE,
            &mut handle,
        )
    })?;
    let h = Nvs(handle);
    let mut old = 0;
    let rc = unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut old) };
    if rc != s::ESP_ERR_NVS_NOT_FOUND {
        ok(rc)?;
        if old > guard.boot_id {
            return Err(Err::State);
        }
    }
    ok(unsafe { s::nvs_set_blob(h.0, c"handoff".as_ptr(), b.as_ptr().cast(), b.len()) })?;
    ok(unsafe { s::nvs_set_u64(h.0, c"boot".as_ptr(), guard.boot_id) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    let mut handle = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"ota_ctrl".as_ptr(),
            s::nvs_open_mode_t_NVS_READONLY,
            &mut handle,
        )
    })?;
    let h = Nvs(handle);
    let mut actual = [0; crab_update::recovery_handoff::HANDOFF_BYTES];
    let mut len = actual.len();
    let mut floor = 0;
    ok(unsafe {
        s::nvs_get_blob(
            h.0,
            c"handoff".as_ptr(),
            actual.as_mut_ptr().cast(),
            &mut len,
        )
    })?;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut floor) })?;
    if len != actual.len() || actual != b || floor != guard.boot_id {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[optimize(size)]
fn verify_recovery_image(parts: &Parts, rec: Image) -> Result<(), Err> {
    let mut scratch = [0; 2048];
    let mut at = 0;
    let mut hash = Sha256::new();
    while at < rec.bytes as usize {
        let n = (rec.bytes as usize - at).min(scratch.len());
        parts.all[3].read(at, &mut scratch[..n], 0)?;
        hash.update(&scratch[..n]);
        at += n;
    }
    if <[u8; 32]>::from(hash.finalize()) != rec.sha256 {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[optimize(size)]
fn receive_recovery(
    session: &RestoreSession<'_>,
    parts: &Parts,
    j: &Journal,
    a: Anchor,
) -> Result<(), Err> {
    use crab_update::recovery::Phase;
    use std::io::Read;
    session.check()?;
    if j.phase() != Phase::RecoveryOwned || mirror_load()? != a {
        return Err(Err::Denied);
    }
    parts.current_main()?;
    let (req, mut stream) =
        session.exchange(j, a, Operation::RecoveryStage, Purpose::RecoveryImage, None)?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let grant = wire::read_result_prefix(&mut stream, control::GRANT_BYTES).map_err(|_| Err::Io)?;
    control::verify_grant(&grant, &session.keys.authority, req).map_err(|_| Err::Denied)?;
    let rec = session.plan.recovery_image();
    let mut header = [0; 48];
    stream.read_exact(&mut header).map_err(|_| Err::Io)?;
    let lengths = [
        u32::from_le_bytes(header[8..12].try_into().unwrap()),
        u32::from_le_bytes(header[12..16].try_into().unwrap()),
    ];
    if &header[..8] != b"TR4RS1\0\0"
        || lengths
            .iter()
            .any(|n| *n == 0 || *n as usize > crab_update::manifest::MAX_MANIFEST)
        || header[16..20] != rec.bytes.to_le_bytes()
        || header[20..28] != j.tx().generation.to_le_bytes()
        || header[28..44] != j.tx().id
        || header[44..48] != j.revision().to_le_bytes()
    {
        return Err(Err::Integrity);
    }
    let mut scratch = [0; 2048];
    for (role, n) in lengths.into_iter().enumerate() {
        let mut hash = Sha256::new();
        let mut at = 0;
        while at < n as usize {
            let len = (n as usize - at).min(scratch.len());
            stream
                .read_exact(&mut scratch[..len])
                .map_err(|_| Err::Io)?;
            hash.update(&scratch[..len]);
            at += len;
        }
        let mut signature = [0; 64];
        stream.read_exact(&mut signature).map_err(|_| Err::Io)?;
        session
            .plan
            .verify_manifest_digest_signature(role, hash.finalize().into(), &signature)
            .map_err(|_| Err::Denied)?;
    }
    let partition = parts.all[3];
    if rec.bytes == 0
        || rec.bytes % 16 != 0
        || rec.bytes as usize > partition.size()
        || unsafe { s::esp_ota_get_next_update_partition(parts.all[2].0) } != partition.0
    {
        return Err(Err::Layout);
    }
    session.check()?; // no app erase if the maintenance lease expired
    let mut handle = 0;
    ok(unsafe { s::esp_ota_begin(partition.0, rec.bytes as usize, &mut handle) })?;
    let result = (|| {
        let mut at = 0;
        let mut hash = Sha256::new();
        while at < rec.bytes as usize {
            session.check()?;
            let n = (rec.bytes as usize - at).min(scratch.len());
            stream.read_exact(&mut scratch[..n]).map_err(|_| Err::Io)?;
            hash.update(&scratch[..n]);
            ok(unsafe { s::esp_ota_write(handle, scratch.as_ptr().cast(), n) })?;
            at += n;
        }
        if stream.read(&mut [0; 1]).map_err(|_| Err::Io)? != 0
            || <[u8; 32]>::from(hash.finalize()) != rec.sha256
        {
            return Err(Err::Integrity);
        }
        Ok(())
    })();
    if let Err(e) = result {
        unsafe { s::esp_ota_abort(handle) };
        return Err(e);
    }
    ok(unsafe { s::esp_ota_end(handle) })?;
    verify_recovery_image(parts, rec)?;
    parts.current_main()?;
    Ok(())
}
/// Common protected continuation for live and interrupted old-main boots.
#[optimize(size)]
#[inline(never)]
pub(super) fn continue_handoff(
    parts: &Parts,
    session: &RestoreSession<'_>,
    mut j: Journal,
    mut a: Anchor,
) -> Result<(), Err> {
    use crab_update::recovery::Phase;
    if parts.main_hash(session.image.bytes as usize)? != session.image.sha256 || mirror_load()? != a
    {
        return Err(Err::Integrity);
    }
    if j.phase() == Phase::BackupDurable {
        session.grant(&j, a, Operation::RecoveryOwn)?;
        (j, a) = session.advance(
            parts,
            &j,
            a,
            Operation::RecoveryOwn,
            Evidence::RecoveryOwned,
        )?;
    }
    if j.phase() == Phase::RecoveryOwned {
        receive_recovery(session, parts, &j, a)?;
        session.grant(&j, a, Operation::RecoveryStage)?;
        (j, a) = session.advance(
            parts,
            &j,
            a,
            Operation::RecoveryStage,
            Evidence::RecoveryReadback(session.plan.recovery_image()),
        )?;
    }
    if j.phase() != Phase::RecoveryStaged {
        return Err(Err::State);
    }
    verify_recovery_image(parts, session.plan.recovery_image())?;
    session.grant(&j, a, Operation::SelectRecovery)?;
    parts.current_main()?;
    session.check()?;
    ok(unsafe { s::esp_ota_set_boot_partition(parts.all[3].0) })?;
    std::thread::sleep(std::time::Duration::from_millis(100));
    unsafe { s::esp_restart() }
}
#[optimize(size)]
#[inline(never)]
fn handoff_to_recovery(state: &BackupDurable) -> Result<(), Err> {
    let parts = Parts::discover()?;
    parts.current_main()?;
    let keys = Keys::open(&state.boot.provision)?;
    let (image, _, _) =
        image_identity(&state.boot.local.receipt, &keys.authority).map_err(|_| Err::Denied)?;
    let board = state.boot.provision.board_id();
    let session = RestoreSession {
        provision: &state.boot.provision,
        keys: &keys,
        link: RouteLink::Live(&state.guard),
        plan: &state.guard.plan,
        boot: state.guard.boot_id,
        board: &board,
        image,
    };
    continue_handoff(&parts, &session, state.journal.clone(), state.anchor)
}
/// Single background attempt, only after an installed continuation is ready.
/// The production worker must call it at lower priority than the scan, with
/// configured live link/time. A failed pre-admission attempt leaves logic
/// untouched; once admitted, the function must not retry or restart the scan.
#[optimize(size)]
fn run_once(
    boot: BootContext,
    sender: &crate::board::ota_admission::Sender,
    pending: PendingLive<SdkTls>,
) -> Result<BackupDurable, Err> {
    let (request, waiter) = crate::board::ota_admission::request(pending.permit);
    sender.try_send(request).map_err(|_| Err::State)?;
    let guard = waiter.wait().map_err(|_| Err::State)?;
    prepare_backup(boot, guard, pending.session)
}
// Explicit synthetic test only. On pending restart the dispatcher executes
// before setting this flag, so no reset loop is possible.
#[cfg(feature = "transient4-production-runtime-test")]
static TEST_CUT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "transient4-production-runtime-test")]
pub(super) fn set_test_cut(cut: u8) {
    TEST_CUT.store(cut, std::sync::atomic::Ordering::Release);
}
#[cfg(feature = "transient4-production-runtime-test")]
#[optimize(size)]
fn test_cut(cut: u8) {
    if TEST_CUT.load(std::sync::atomic::Ordering::Acquire) == cut {
        println!("TR4_ACTUAL_SOFTWARE_CUT {cut}");
        std::thread::sleep(std::time::Duration::from_millis(100));
        unsafe { s::esp_restart() }
    }
}
/// LAN wake is handled by the existing background worker, never the scan.
/// Accept only the enrolled numeric host; DNS/NAT deployments retain polling.
struct LanWake {
    socket: std::net::UdpSocket,
    peer: std::net::IpAddr,
    board: [u8; 32],
    key: VerifyingKey,
    pending: Option<(std::net::SocketAddr, [u8; 32], std::time::Instant)>,
    next_challenge: std::time::Instant,
}
impl LanWake {
    #[optimize(size)]
    fn open(boot: &BootContext) -> Option<Self> {
        let peer = boot.provision.host.parse().ok()?;
        let socket = std::net::UdpSocket::bind(("0.0.0.0", crab_update::transient_probe::WAKE_PORT)).ok()?;
        socket.set_nonblocking(true).ok()?;
        Some(Self { socket, peer, board: crab_update::transient_probe::board_hash(&boot.provision.board_id()),
            key: VerifyingKey::from_sec1_bytes(&boot.provision.authority).ok()?, pending: None,
            next_challenge: std::time::Instant::now() })
    }
    #[optimize(size)]
    fn ready(&mut self) -> bool {
        use crab_update::transient_probe as wire;
        use std::time::{Duration, Instant};
        let mut packet = [0; wire::WAKE_WITH_TIME_BYTES + 1];
        let Ok((n, from)) = self.socket.recv_from(&mut packet) else { return false };
        if from.ip() != self.peer { return false; }
        let now = Instant::now();
        if packet[..n] == wire::wake_request(self.board) {
            if now < self.next_challenge { return false; }
            self.next_challenge = now + Duration::from_secs(1);
            let Ok(challenge) = nonce() else { return false };
            self.pending = Some((from, challenge, now));
            let _ = self.socket.send_to(&wire::wake_challenge(self.board, challenge), from);
            return false;
        }
        let Some((source, challenge, issued)) = self.pending else { return false };
        if from != source || !matches!(n, wire::WAKE_PROOF_BYTES | wire::WAKE_WITH_TIME_BYTES) || now.duration_since(issued) > Duration::from_secs(3) { return false; }
        // Every challenge is consumed once, even on a bad signature. A replay
        // cannot initiate another connection, nor can a wake grant flash rights.
        self.pending = None;
        if !wire::verify_wake(&packet[..wire::WAKE_PROOF_BYTES], self.board, challenge, &self.key) { return false; }
        if super::clock_ms().is_none() {
            if n != wire::WAKE_WITH_TIME_BYTES || super::trusted_clock::install_lan(&packet[wire::WAKE_PROOF_BYTES..n], challenge, issued.elapsed().as_millis() as u64).is_err() { return false; }
        }
        super::clock_ms().is_some()
    }
}

/// MQTT controller-initiated wake, only when the project option and the
/// MQTT service lease are active. Never grants an update on its own.
struct MqttWake {
    gate:crab_update::mqtt_stream::WakeGate,
    up:String,
    start:std::time::Instant,
    pending:Option<([u8;32],std::time::Instant)>,
}
impl MqttWake {
    #[optimize(size)]
    fn open(boot:&BootContext)->Option<Self>{
        std::hint::black_box(b"CRAB_MQTT_OTA_MAIN_V1");
        let board=boot.provision.board_id();
        let key=VerifyingKey::from_sec1_bytes(&boot.provision.authority).ok()?;
        crate::board::mqtt::set_ota_control(&board);
        Some(Self{gate:crab_update::mqtt_stream::WakeGate::new(crab_update::transient_probe::board_hash(&board),key),
            up:format!("crab/ota/v1/{board}/ctl/up"),start:std::time::Instant::now(),pending:None})
    }
    #[optimize(size)]
    fn ready(&mut self)->Option<[u8;16]>{
        use crab_update::mqtt_stream as wire;
        use crate::board::mqtt;
        if !mqtt::ota_enabled()||!net::link_ready(){self.gate.cancel();self.pending=None;return None;}
        let packet=mqtt::take_ota_control()?;
        let now=self.start.elapsed().as_millis() as u64;
        if packet.len()==wire::WAKE_REQ {
            let nonce=nonce().ok()?;
            if let Some(challenge)=self.gate.request(true,now,&packet,nonce).ok()? {
                self.pending=Some((nonce,std::time::Instant::now()));
                mqtt::reply_ota_control(self.up.clone(),challenge.to_vec());
            }
            return None;
        }
        if packet.len()<wire::WAKE_PROOF{return None;}
        let (challenge,issued)=self.pending.take()?;
        let session=self.gate.verify(true,now,&packet[..wire::WAKE_PROOF]).ok()?;
        // Install only independently signed trusted time bound to the exact
        // fresh challenge. No broker-derived time or relaxed TLS validation.
        if super::clock_ms().is_none(){
            super::trusted_clock::install_lan(&packet[wire::WAKE_PROOF..],challenge,issued.elapsed().as_millis() as u64).ok()?;
        }
        (super::clock_ms().is_some()&&mqtt::ota_enabled()).then_some(session)
    }
}
/// A read-only signed discovery reply is processed by the existing OTA
/// worker, not by the scan or MQTT callback. No wake or flash grant here.
#[optimize(size)]
fn mqtt_discovery_tick(boot:&BootContext,next:&mut std::time::Instant) {
    use crab_update::mqtt_discovery::{Board,Topics};
    use std::time::{Duration,Instant};
    let Some(req)=super::super::mqtt::take_ota_discovery() else {return;};
    if Instant::now()<*next{return;}
    *next=Instant::now()+Duration::from_secs(1);
    let Ok(topics)=Topics::new("ota") else{return;};
    let Ok(challenge)=topics.parse_request(&req) else{return;};
    let Ok(keys)=Keys::open(&boot.provision) else{return;};
    // Discovery intentionally does not disclose project names, credentials
    // or module hashes. The enrolled device id and signed capability suffice.
    let id=boot.provision.board_id();
    let board=Board{id:id.clone(),name:id.clone(),chip:"esp32c6".into(),
        version:env!("CARGO_PKG_VERSION").into(),build_id:"transient4".into(),capabilities:if cfg!(feature="mqtt-ota"){"discovery,mqtt_ota1"}else{"discovery"}.into()};
    let Ok(reply)=board.sign(&topics,challenge,&keys.device) else{return;};
    let Ok(topic)=topics.response(&id) else{return;};
    super::super::mqtt::reply_ota_discovery(topic,reply);
}

/// Only contact the enrolled endpoint on an authenticated LAN wake or an
/// explicit USB request. No unsolicited periodic calls. Rejected pre-admission exchanges never
/// stop the scan. After a request has been posted, no automatic retry may
/// resume a possibly already-quiesced scan.
#[optimize(size)]
#[inline(never)]
pub(super) fn worker(boot: BootContext, sender: crate::board::ota_admission::Sender) {
    use std::{thread, time::{Duration, Instant}};
    let mut lan_wake = None;
    let mut next_bind = Instant::now();
    let mut next_discovery=Instant::now();
    let mut mqtt_wake=if cfg!(feature="mqtt-ota"){MqttWake::open(&boot)}else{None};
    let (pending,_mqtt_route) = loop {
        mqtt_discovery_tick(&boot,&mut next_discovery);
        let queued = REQUEST.load(Ordering::Acquire);
        let mut action = if (queued == 1 || queued == 2)
            && REQUEST.compare_exchange(queued, 3, Ordering::AcqRel, Ordering::Acquire).is_ok()
        { queued } else { 0 };
        let link_ready = net::link_ready();
        if !link_ready { lan_wake = None; }
        if link_ready && lan_wake.is_none() && Instant::now() >= next_bind {
            lan_wake = LanWake::open(&boot);
            next_bind = Instant::now() + Duration::from_secs(5);
        }
        let mut mqtt_route=None;
        if link_ready&&action==0 {
            if let Some(session)=mqtt_wake.as_mut().and_then(MqttWake::ready){
                let mut config=crab_master_rs::recovery_config::Config::default();
                if crate::board::mqtt::ota_enabled()&&crate::board::mqtt::recovery_snapshot(&mut config){
                    if let Ok(route)=crate::board::ota_tls::MqttRouteGuard::enter(session,config){
                        action=poll(&boot).unwrap_or(0);
                        if action!=0&&crate::board::mqtt::ota_enabled(){mqtt_route=Some(route);}else{action=0;}
                    }
                }
            }
        }
        let woken = link_ready && action == 0 && mqtt_route.is_none() && lan_wake.as_mut().is_some_and(LanWake::ready);
        if woken {
            action = poll(&boot).unwrap_or(0);
        }
        #[cfg(feature = "transient4-production-runtime-test")]
        let action = if !super::trusted_clock::managed() { 2 } else { action };
        if action == 1 {
            let _ = probe(&boot);
            if queued == 1 { REQUEST.store(0, Ordering::Release); }
            continue;
        }
        if action == 3 {
            let _ = logic(&boot);
            continue;
        }
        if action != 2 {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        if net::link_ready() && super::clock_ms().is_some() {
            if let Ok(pending) = boot.negotiate() {
                break (pending,mqtt_route);
            }
        }
        REQUEST.store(0, Ordering::Release);
        thread::sleep(Duration::from_secs(5));
    };
    println!("ota verified offer");
    match run_once(boot, &sender, pending) {
        Ok(state) => {
            if let Err(e) = handoff_to_recovery(&state) {
                println!("err ota durable handoff: {e:?}; restarting for pending recovery");
                // Keep the management guard and physical Wi-Fi alive until the
                // controlled reset. Dropping it here can stop the Wi-Fi driver
                // while lwIP still has pending TCP output. The durable journal
                // is authoritative and the next boot runs the pending dispatcher,
                // never the normal scan. This path is not a reboot loop.
                unsafe { s::esp_restart() }
            }
        }
        Err(e) => println!("err ota admitted continuation: {e:?}"),
    }
}
/// Compile/link probe only, never calls network/flash functions. Production
/// entry stays unchanged until the temporary recovery itself is provisioned.
#[cfg(feature = "transient4-runtime-test")]
#[optimize(size)]
pub(super) fn retain_link() {
    std::hint::black_box(BootContext::negotiate as *const ());
    std::hint::black_box(prepare_backup as *const ());
    std::hint::black_box(run_once as *const ());
    std::hint::black_box(handoff_to_recovery as *const ());
}
