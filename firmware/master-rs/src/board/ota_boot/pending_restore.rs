//! Actual pending new-main restoration. No normal scan or application I/O
//! until a full independently verified restore and signed Complete receipt.
//! Explicit candidate only until the boot dispatcher, interrupted old-main
//! resume and real complete physical flow are validated.
#![allow(dead_code)]
use super::*;
use super::{
    live::{self, Keys},
    pending_link::PendingLink,
};
use crab_master_rs::storage::{
    extents::{archive::Reader, ExtentStorage, Layout, ReclaimStep, Restore},
    Flash,
};
use crab_update::{
    archive_wire::{ArchiveStream, Download},
    control::{self, wire, Operation, Purpose, Request},
    lease_receipt::verify_fresh,
    local_completion::{image_identity, verify_fresh_install, LocalRecord, RECEIPT_BYTES},
    next_transaction::CompactOffer,
    preflight::{OtaState, Rights, Slot},
    recovery::{Backup, Evidence, Image, Phase, Plan, Proof},
    recovery_handoff::{RecoveryHandoff, HANDOFF_BYTES},
    recovery_journal::{record_digest, DeviceStorage, Store},
};
use std::rc::Rc;
#[optimize(size)]
fn retire_old_recovery(
    parts: &Parts,
    j: &Journal,
    plan: &Plan,
    target: Target,
    obs: MainObservation,
) -> Result<Proof<Evidence>, Err> {
    let intent =
        lease_guard::InvalidateHeader::authorize(j, plan, target, obs).map_err(|_| Err::Denied)?;
    parts.current_main()?;
    if intent.erase_range() != (parts.all[3].address()..parts.all[3].address() + SECTOR as u32) {
        return Err(Err::Bounds);
    }
    let mut records = [s::esp_ota_select_entry_t {
        ota_seq: 0,
        seq_label: [0; 20],
        ota_state: 0,
        crc: 0,
    }; 2];
    for (i, r) in records.iter_mut().enumerate() {
        let mut raw = [0; 32];
        parts.all[4].read(i * SECTOR, &mut raw, 0)?;
        r.ota_seq = u32::from_le_bytes(raw[..4].try_into().unwrap());
        r.seq_label.copy_from_slice(&raw[4..24]);
        r.ota_state = u32::from_le_bytes(raw[24..28].try_into().unwrap());
        r.crc = u32::from_le_bytes(raw[28..32].try_into().unwrap());
    }
    let active =
        usize::try_from(unsafe { s::bootloader_common_get_active_otadata(records.as_mut_ptr()) })
            .map_err(|_| Err::State)?;
    if active > 1
        || records[active].ota_seq == 0
        || (records[active].ota_seq - 1) % 2 != 0
        || records[active].ota_state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID
    {
        return Err(Err::State);
    }
    parts.all[3].erase(0, SECTOR, 0)?;
    // Never erase the CRC-valid active main OTA selection. Retire only the
    // inactive record (even if already erased); verify actual SDK selection.
    parts.all[4].erase((1 - active) * SECTOR, SECTOR, 0)?;
    parts.current_main()?;
    let mut state = 0;
    let rc = unsafe { s::esp_ota_get_state_partition(parts.all[3].0, &mut state) };
    if rc != s::ESP_ERR_NOT_FOUND || unsafe { s::esp_ota_check_rollback_is_possible() } {
        return Err(Err::State);
    }
    let mut after = obs;
    after.sha256 = parts.main_hash(plan.main_image().bytes as usize)?;
    intent
        .finish(j, plan, target, after, &parts.header()?)
        .map_err(|_| Err::Denied)
}
#[derive(Clone)]
struct RestorePermit(Rc<RuntimePermit>);
impl Authority for RestorePermit {
    #[optimize(size)]
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        access != Access::MapXip && self.0.allows(stamp, address, len, access)
    }
}
struct RestoreNor {
    part: Part,
    region: Region,
    permit: RestorePermit,
}
impl RestoreNor {
    #[optimize(size)]
    fn min(&self) -> usize {
        if self.region == Region::Leased {
            SECTOR
        } else {
            0
        }
    }
    #[optimize(size)]
    fn allowed(&self, at: usize, n: usize, access: Access) -> bool {
        self.permit.allows(
            self.permit.0.stamp,
            Address {
                region: self.region,
                offset: at,
            },
            n,
            access,
        )
    }
}
impl Flash for RestoreNor {
    #[optimize(size)]
    fn size(&self) -> usize {
        self.part.size()
    }
    #[optimize(size)]
    fn read(&self, at: usize, buf: &mut [u8]) -> bool {
        self.allowed(at, buf.len(), Access::Read) && self.part.read(at, buf, self.min()).is_ok()
    }
    #[optimize(size)]
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        self.allowed(at, b.len(), Access::Write) && self.part.write(at, b, self.min()).is_ok()
    }
    #[optimize(size)]
    fn erase(&mut self, at: usize, n: usize) -> bool {
        self.allowed(at, n, Access::Erase) && self.part.erase(at, n, self.min()).is_ok()
    }
}
struct RoutedDownload(Download<SdkTls>);
use crate::board::ota_tls::SdkTls;
impl crab_master_rs::storage::extents::archive::Source for RoutedDownload {
    #[optimize(size)]
    fn read_exact(&mut self, b: &mut [u8]) -> bool {
        std::io::Read::read_exact(&mut self.0, b).is_ok()
    }
    #[optimize(size)]
    fn eof(&mut self) -> bool {
        self.0.finish().is_ok()
    }
}
pub(super) enum RouteLink<'a> {
    Live(&'a crate::board::ota_admission::QuiescedUpdate),
    Pending(&'a PendingLink),
}
pub(super) struct RestoreSession<'a> {
    pub(super) provision: &'a Provision,
    pub(super) keys: &'a Keys,
    pub(super) link: RouteLink<'a>,
    pub(super) plan: &'a Plan,
    pub(super) boot: u64,
    pub(super) board: &'a str,
    pub(super) image: Image,
}
impl RestoreSession<'_> {
    #[optimize(size)]
    pub(super) fn check(&self) -> Result<(), Err> {
        match self.link {
            RouteLink::Live(guard) => live::link(guard),
            RouteLink::Pending(pending) => pending.check(),
        }
    }
    #[optimize(size)]
    pub(super) fn connect(&self) -> Result<SdkTls, Err> {
        match self.link {
            RouteLink::Live(guard) => {
                live::link(guard)?;
                SdkTls::connect_provisioned(self.provision).map_err(|_| Err::Io)
            }
            RouteLink::Pending(pending) => pending.connect(self.provision),
        }
    }
    #[optimize(size)]
    fn nonce(&self) -> Result<[u8; 32], Err> {
        match self.link {
            RouteLink::Live(guard) => {
                live::link(guard)?;
                live::nonce()
            }
            RouteLink::Pending(pending) => pending.nonce(),
        }
    }

    #[optimize(size)]
    pub(super) fn req(&self, j: &Journal, a: Anchor, op: Operation) -> Result<Request, Err> {
        Ok(Request {
            op,
            anchor: a,
            tx_id: j.tx().id,
            plan_binding: j.binding(),
            board_hash: Sha256::digest(self.board.as_bytes()).into(),
            boot_id: self.boot,
            nonce: self.nonce()?,
            journal_boot_id: j.boot_id(),
        })
    }
    #[optimize(size)]
    pub(super) fn exchange(
        &self,
        j: &Journal,
        a: Anchor,
        op: Operation,
        purpose: Purpose,
        prepared: Option<control::Prepared>,
    ) -> Result<(Request, SdkTls), Err> {
        let req = self.req(j, a, op)?;
        let mut stream = self.connect()?;
        wire::send_route(&mut stream, purpose, req).map_err(|_| Err::Io)?;
        live::attest(&mut stream, req, self.image, self.keys, prepared)?;
        Ok((req, stream))
    }
    #[optimize(size)]
    pub(super) fn grant(
        &self,
        j: &Journal,
        a: Anchor,
        op: Operation,
    ) -> Result<(Request, Vec<u8>), Err> {
        let (req, mut stream) = self.exchange(j, a, op, Purpose::Grant, None)?;
        stream.finish_write().map_err(|_| Err::Io)?;
        let grant = wire::read_result(&mut stream, control::GRANT_BYTES).map_err(|_| Err::Io)?;
        control::verify_grant(&grant, &self.keys.authority, req).map_err(|_| Err::Denied)?;
        Ok((req, grant))
    }
    #[optimize(size)]
    pub(super) fn advance(
        &self,
        parts: &Parts,
        j: &Journal,
        a: Anchor,
        op: Operation,
        value: Evidence,
    ) -> Result<(Journal, Anchor), Err> {
        self.check()?;
        let proof = Proof {
            tx: j.tx(),
            revision: j.revision(),
            value,
        };
        let next = j.next(self.plan, proof).map_err(|_| Err::Denied)?;
        let Anchor::Committed { slot, .. } = a else {
            return Err(Err::State);
        };
        let anchor = Anchor::Committed {
            slot: match slot {
                RecordSlot::A => RecordSlot::B,
                RecordSlot::B => RecordSlot::A,
            },
            generation: j.tx().generation,
            revision: next.revision(),
            sha256: record_digest(&next).ok_or(Err::Integrity)?,
        };
        live::write_inactive(parts, a, anchor, &next)?;
        let (req, mut stream) = self.exchange(
            j,
            a,
            op,
            Purpose::Advance,
            Some(control::Prepared { anchor, proof }),
        )?;
        stream.finish_write().map_err(|_| Err::Io)?;
        let ack = wire::read_result(&mut stream, control::COMMIT_BYTES).map_err(|_| Err::Io)?;
        control::verify_commit(&ack, &self.keys.authority, req, anchor).map_err(|_| Err::Denied)?;
        live::publish_verified(a, anchor)?;
        Ok((next, anchor))
    }
    #[optimize(size)]
    fn source(&self, j: &Journal, a: Anchor) -> Result<RoutedDownload, Err> {
        let (req, stream) = self.exchange(j, a, Operation::Current, Purpose::Archive, None)?;
        Ok(RoutedDownload(
            Download::begin(
                stream,
                &req.payload().map_err(|_| Err::Integrity)?,
                j.backup(),
            )
            .map_err(|_| Err::Io)?,
        ))
    }
}
struct ReconcileNor<'a> {
    parts: &'a Parts,
}
impl DeviceStorage for ReconcileNor<'_> {
    type Error = Err;
    #[optimize(size)]
    fn read(&mut self, slot: RecordSlot, at: usize, out: &mut [u8]) -> Result<(), Err> {
        self.parts.all[match slot {
            RecordSlot::A => 5,
            RecordSlot::B => 6,
        }]
        .read(at, out, 0)
    }
    #[optimize(size)]
    fn erase(&mut self, _: RecordSlot) -> Result<(), Err> {
        Err(Err::Denied)
    }
    #[optimize(size)]
    fn program(&mut self, _: RecordSlot, _: usize, _: &[u8]) -> Result<(), Err> {
        Err(Err::Denied)
    }
    #[optimize(size)]
    fn anchor(&mut self) -> Result<Anchor, Err> {
        mirror_load()
    }
    #[optimize(size)]
    fn compare_anchor(&mut self, old: Anchor, next: Anchor) -> Result<bool, Err> {
        live::publish_verified(old, next)?;
        Ok(true)
    }
}
#[optimize(size)]
pub(super) fn pending_candidate(
    parts: &Parts,
    plan: &Plan,
) -> Result<Option<(Anchor, Journal)>, Err> {
    Store::new(ReconcileNor { parts })
        .reconciliation_candidate(plan)
        .map_err(|_| Err::Integrity)
}
#[optimize(size)]
pub(super) fn reconcile(
    parts: &Parts,
    session: &RestoreSession<'_>,
    j: &Journal,
    a: Anchor,
) -> Result<(Journal, Anchor), Err> {
    let mut store = Store::new(ReconcileNor { parts });
    let Some((candidate, successor)) = store
        .reconciliation_candidate(session.plan)
        .map_err(|_| Err::Integrity)?
    else {
        return Ok((j.clone(), a));
    };
    match session.grant(&successor, candidate, Operation::Current) {
        Ok((req, grant)) => {
            let accepted = store
                .reconcile_successor(
                    session.plan,
                    a,
                    candidate,
                    &session.keys.authority,
                    session.boot,
                    req.nonce,
                    &grant,
                )
                .map_err(|_| Err::Denied)?;
            Ok((accepted, candidate))
        }
        Err(_) => {
            // Old Complete is served on the Completion route, not Grant.
            // Its caller must positively verify the old signed receipt before
            // attempting the exact Next again. A rejection is not rollback.
            if j.phase() != Phase::Complete || j.matches(session.plan) {
                session.grant(j, a, Operation::Current)?;
            }
            Ok((j.clone(), a))
        }
    }
}
#[optimize(size)]
fn restore_crbs(
    parts: &Parts,
    session: &RestoreSession<'_>,
    j: &Journal,
    a: Anchor,
    target: Target,
    obs: MainObservation,
) -> Result<Backup, Err> {
    let header = parts.header()?;
    let (req, grant) = session.grant(j, a, Operation::Current)?;
    let lease = verify_fresh(
        &grant,
        &session.keys.authority,
        session.plan,
        j,
        a,
        session.boot,
        req.nonce,
    )
    .map_err(|_| Err::Denied)?
    .open_lease(a, session.plan, j, target, obs, &header)
    .map_err(|_| Err::Denied)?
    .into_lease();
    let layout = Layout::transient4("esp32c6").ok_or(Err::Layout)?;
    let mut reader = Reader::open(session.source(j, a)?, layout).map_err(|_| Err::Integrity)?;
    let mut scratch = [0; 1024];
    while reader.next_entry().map_err(|_| Err::Integrity)?.is_some() {
        while reader.read_body(&mut scratch).map_err(|_| Err::Integrity)? != 0 {}
    }
    reader.finish().map_err(|_| Err::Integrity)?;
    let stamp = Stamp {
        generation: j.tx().generation,
        transaction: j.tx().id,
        revision: j.revision(),
        boot_id: session.boot,
        role: Role::Restore,
    };
    let permit = RestorePermit(Rc::new(RuntimePermit {
        lease,
        journal: j.clone(),
        stamp,
    }));
    let mut leased = RestoreNor {
        part: parts.all[3],
        region: Region::Leased,
        permit: permit.clone(),
    };
    if !leased.erase(SECTOR, leased.size() - SECTOR) {
        return Err(Err::Io);
    }
    let permanent = RestoreNor {
        part: parts.all[8],
        region: Region::Permanent,
        permit: permit.clone(),
    };
    let mut store = ExtentStorage::open(permanent, Some(leased), permit, stamp, layout)
        .map_err(|_| Err::Integrity)?;
    let mut reader = Reader::open(session.source(j, a)?, layout).map_err(|_| Err::Integrity)?;
    while store.reclaim_abandoned_next().map_err(|_| Err::Integrity)? != ReclaimStep::Idle {}
    while let Some(entry) = reader.next_entry().map_err(|_| Err::Integrity)? {
        let reserve = store.begin_restore(&entry).map_err(|_| Err::Integrity)? == Restore::Reserved;
        if reserve {
            while store.erase_next().map_err(|_| Err::Io)? {}
        }
        loop {
            let len = reader.read_body(&mut scratch).map_err(|_| Err::Integrity)?;
            if len == 0 {
                break;
            }
            if reserve {
                store.write_next(&scratch[..len]).map_err(|_| Err::Io)?;
            }
        }
        if reserve {
            store.commit().map_err(|_| Err::Integrity)?;
        }
    }
    reader.finish().map_err(|_| Err::Integrity)?;
    let actual = live::measure(&store)?;
    if actual != j.backup() {
        return Err(Err::Integrity);
    }
    drop(store);
    Ok(actual)
}
#[optimize(size)]
pub(super) fn record(parts: &Parts) -> Result<(Anchor, Journal), Err> {
    let a = mirror_load()?;
    let Anchor::Committed { slot, .. } = a else {
        return Err(Err::State);
    };
    let mut raw = Box::new([0; RECORD_BYTES]);
    parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }]
    .read(0, raw.as_mut_slice(), 0)?;
    Ok((
        a,
        crab_update::recovery_journal::decode_anchored_record(&raw, a).ok_or(Err::Integrity)?,
    ))
}
#[optimize(size)]
pub(super) fn offer() -> Result<CompactOffer, Err> {
    Ok(offer_with_route()?.0)
}
#[optimize(size)]
fn offer_with_route()->Result<(CompactOffer,Option<[u8;16]>),Err>{
    let h=nvs_open(false)?;let mut b=[0;416+crab_update::mqtt_stream::ROUTE_BYTES];let mut len=b.len();
    ok(unsafe{s::nvs_get_blob(h.0,c"next_plan".as_ptr(),b.as_mut_ptr().cast(),&mut len)})?;
    if len!=416&&len!=b.len(){return Err(Err::Integrity);}
    let mut input=&b[..416];let offer=CompactOffer::read_from(&mut input).map_err(|_|Err::Integrity)?;
    if !input.is_empty(){return Err(Err::Integrity);}
    let route=if len==416{None}else{
        let p=load_provision()?;let keys=Keys::open(&p)?;
        Some(crab_update::mqtt_stream::verify_route(crab_update::transient_probe::board_hash(&p.board_id()),offer.transaction,keys.device.verifying_key(),&b[416..]).map_err(|_|Err::Denied)?.ok_or(Err::Denied)?)
    };
    Ok((offer,route))
}
#[optimize(size)]
fn pending_mqtt_route(seed:&RecoveryHandoff,transaction:crab_update::recovery::Transaction)->Result<Option<crate::board::ota_tls::MqttRouteGuard>,Err>{
    let (offer,route)=offer_with_route()?;
    if offer.transaction!=transaction{return Err(Err::Denied);}
    let Some(session)=route else{return Ok(None)};
    let (config,digest)=crate::board::recovery_config::load_saved_config().map_err(|_|Err::Integrity)?;
    if digest!=seed.config_sha256{return Err(Err::Denied);}
    Ok(Some(crate::board::ota_tls::MqttRouteGuard::enter(session,config).map_err(|_|Err::Denied)?))
}
#[optimize(size)]
fn ctrl_nvs(write: bool) -> Result<Nvs, Err> {
    let mode = if write {
        s::nvs_open_mode_t_NVS_READWRITE
    } else {
        s::nvs_open_mode_t_NVS_READONLY
    };
    let mut h = 0;
    ok(unsafe {
        s::nvs_open_from_partition(c"ota_anchor".as_ptr(), c"ota_ctrl".as_ptr(), mode, &mut h)
    })?;
    Ok(Nvs(h))
}
#[optimize(size)]
pub(super) fn handoff() -> Result<RecoveryHandoff, Err> {
    let h = ctrl_nvs(false)?;
    let mut b = [0; HANDOFF_BYTES];
    let mut n = b.len();
    ok(unsafe { s::nvs_get_blob(h.0, c"handoff".as_ptr(), b.as_mut_ptr().cast(), &mut n) })?;
    if n != b.len() {
        return Err(Err::Integrity);
    }
    RecoveryHandoff::decode(&b).map_err(|_| Err::Integrity)
}
#[optimize(size)]
pub(super) fn bump_boot(
    j: &Journal,
    handoff: &RecoveryHandoff,
    old: &LocalRecord,
) -> Result<u64, Err> {
    let h = ctrl_nvs(true)?;
    let mut n = 0;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut n) })?;
    if n < j.boot_id() || n < handoff.boot_floor || n < old.checkpoint.boot_floor {
        return Err(Err::State);
    }
    let next = n.checked_add(1).ok_or(Err::State)?;
    ok(unsafe { s::nvs_set_u64(h.0, c"boot".as_ptr(), next) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    let h = ctrl_nvs(false)?;
    let mut read = 0;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut read) })?;
    if read != next {
        return Err(Err::Integrity);
    }
    Ok(next)
}
/// Old image after a reset: never start the scan with an outstanding offer
/// or incomplete journal. Authenticate the exact persisted plan and physical
/// image and reconcile only a fresh signed adjacent successor.
#[optimize(size)]
#[inline(never)]
pub(super) fn resume_old_main() -> Result<(), Err> {
    let _lock = LOCK.try_lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let p = load_provision()?;
    let boot_hash = crab_update::manifest::digest(
        "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0",
    )
    .map_err(|_| Err::Integrity)?;
    if p.bootloader_bytes != 22368 || p.bootloader_sha256 != boot_hash {
        return Err(Err::Layout);
    }
    verify_bootloader(22368, boot_hash)?;
    parts.current_main()?;
    let keys = Keys::open(&p)?;
    let board = p.board_id();
    let old = read_local()?.ok_or(Err::Denied)?;
    let (image, seq, epoch) =
        image_identity(&old.receipt, &keys.authority).map_err(|_| Err::Denied)?;
    if parts.main_hash(image.bytes as usize)? != image.sha256 {
        return Err(Err::Integrity);
    }
    let offer = offer()?;
    let plan = offer
        .authorize(
            &board,
            image,
            seq,
            epoch,
            &keys.release,
            &keys.recovery,
            Rights {
                authenticated: true,
                core: true,
                components: true,
            },
        )
        .map_err(|_| Err::Denied)?;
    let (mut anchor, mut j) = record(&parts)?;
    let seed = handoff()?;
    if seed.old != image
        || seed.old_sequence != seq
        || seed.old_epoch != epoch
        || seed.transaction != offer.transaction
        || seed.binding != plan.binding()
        || seed.main != plan.main_image()
        || seed.recovery != plan.recovery_image()
    {
        return Err(Err::Denied);
    }
    let old_complete = j.phase() == Phase::Complete
        && anchor == old.checkpoint.anchor
        && j.tx().generation.checked_add(1) == Some(offer.transaction.generation)
        && j.tx() != offer.transaction;
    if !old_complete {
        if !matches!(
            j.phase(),
            Phase::Prepared | Phase::BackupDurable | Phase::RecoveryOwned | Phase::RecoveryStaged
        ) || offer.transaction != j.tx()
            || !j.matches(&plan)
        {
            return Err(Err::Denied);
        }
        seed.matches(&j, &plan).map_err(|_| Err::Denied)?;
    }
    let boot = bump_boot(&j, &seed, &old)?;
    let _mqtt_route=pending_mqtt_route(&seed,offer.transaction)?;
    let link = PendingLink::start(&seed,&p)?;
    let session = RestoreSession {
        provision: &p,
        keys: &keys,
        link: RouteLink::Pending(&link),
        plan: &plan,
        boot,
        board: &board,
        image,
    };
    (j, anchor) = reconcile(&parts, &session, &j, anchor)?;
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: true,
    };
    let obs = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: image.sha256,
        boot_id: boot,
        sequence: seq,
        security_epoch: epoch,
        backup: None,
    };
    if j.phase() == Phase::Complete {
        if !old_complete || anchor != old.checkpoint.anchor {
            return Err(Err::Denied);
        }
        (j, anchor) = live::retry_prepared(
            &parts,
            &session,
            &j,
            anchor,
            &old,
            &offer,
            target,
            obs,
            &parts.header()?,
        )?;
    }
    if offer.transaction != j.tx() || !j.matches(&plan) {
        return Err(Err::Denied);
    }
    seed.matches(&j, &plan).map_err(|_| Err::Denied)?;
    if j.phase() == Phase::Prepared {
        (j, anchor) =
            live::complete_snapshot(&parts, &session, &j, anchor, target, obs, &parts.header()?)?;
    }
    live::continue_handoff(&parts, &session, j, anchor)
}

/// Must execute before any normal Master or module/output startup. Pending
/// new-main image is independently checked and WAMR health tested before
/// marking valid. All subsequent destructive operations require fresh signed
/// grants and exact local journal observations under exclusive ownership.
#[optimize(size)]
#[inline(never)]
pub(super) fn restore_new_main() -> Result<(), Err> {
    let _lock = LOCK.try_lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let p = load_provision()?;
    let boot_hash = crab_update::manifest::digest(
        "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0",
    )
    .map_err(|_| Err::Integrity)?;
    if p.bootloader_bytes != 22368 || p.bootloader_sha256 != boot_hash {
        return Err(Err::Layout);
    }
    verify_bootloader(22368, boot_hash)?;
    let keys = Keys::open(&p)?;
    let board = p.board_id();
    let old = read_local()?.ok_or(Err::Denied)?;
    let (old_image, seq, epoch) =
        image_identity(&old.receipt, &keys.authority).map_err(|_| Err::Denied)?;
    let offer = offer()?;
    let plan = offer
        .authorize(
            &board,
            old_image,
            seq,
            epoch,
            &keys.release,
            &keys.recovery,
            Rights {
                authenticated: true,
                core: true,
                components: true,
            },
        )
        .map_err(|_| Err::Denied)?;
    let (mut anchor, mut j) = record(&parts)?;
    let seed = handoff()?;
    if seed.old != old_image
        || seed.old_sequence != seq
        || seed.old_epoch != epoch
        || offer.transaction != j.tx()
        || !j.matches(&plan)
        || !matches!(
            j.phase(),
            Phase::MainTrial
                | Phase::MainConfirmed
                | Phase::Handoff
                | Phase::Restoring
                | Phase::Complete
        )
    {
        return Err(Err::Denied);
    }
    seed.matches(&j, &plan).map_err(|_| Err::Denied)?;
    let image = plan.main_image();
    if unsafe { s::esp_ota_get_running_partition() } != parts.all[2].0
        || unsafe { s::esp_ota_get_boot_partition() } != parts.all[2].0
        || parts.main_hash(image.bytes as usize)? != image.sha256
    {
        return Err(Err::Integrity);
    }
    let mut state = 0;
    ok(unsafe { s::esp_ota_get_state_partition(parts.all[2].0, &mut state) })?;
    let wamr = crate::board::engine::Wamr::new().map_err(|_| Err::State)?;
    drop(wamr);
    if state == s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
        if j.phase() != Phase::MainTrial {
            return Err(Err::Denied);
        }
        ok(unsafe { s::esp_ota_mark_app_valid_cancel_rollback() })?;
    } else if state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID {
        return Err(Err::State);
    }
    parts.current_main()?;
    let boot = bump_boot(&j, &seed, &old)?;
    let _mqtt_route=pending_mqtt_route(&seed,offer.transaction)?;
    let link = PendingLink::start(&seed,&p)?;
    let session = RestoreSession {
        provision: &p,
        keys: &keys,
        link: RouteLink::Pending(&link),
        plan: &plan,
        boot,
        board: &board,
        image,
    };
    (j, anchor) = reconcile(&parts, &session, &j, anchor)?;
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: true,
    };
    let observe = |j: &Journal, backup: bool| MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: image.sha256,
        boot_id: boot,
        sequence: plan.sequence(),
        security_epoch: plan.security_epoch(),
        backup: backup.then(|| j.backup()),
    };
    if j.phase() == Phase::MainTrial {
        session.grant(&j, anchor, Operation::Current)?;
        (j, anchor) = session.advance(
            &parts,
            &j,
            anchor,
            Operation::MainConfirm,
            Evidence::MainBoot {
                image,
                boot_id: boot,
                confirmed: true,
            },
        )?;
    }
    if j.phase() == Phase::MainConfirmed {
        session.grant(&j, anchor, Operation::Handoff)?;
        let proof = retire_old_recovery(&parts, &j, &plan, target, observe(&j, true))?;
        (j, anchor) = session.advance(&parts, &j, anchor, Operation::Handoff, proof.value)?;
    }
    if j.phase() == Phase::Handoff {
        if parts.header()?.iter().any(|b| *b != 0xff) {
            return Err(Err::Integrity);
        }
        session.grant(&j, anchor, Operation::RestoreOwn)?;
        (j, anchor) = session.advance(
            &parts,
            &j,
            anchor,
            Operation::RestoreOwn,
            Evidence::RestoreOwnership,
        )?;
    }
    if j.phase() == Phase::Restoring {
        let actual = restore_crbs(&parts, &session, &j, anchor, target, observe(&j, true))?;
        session.grant(&j, anchor, Operation::RestoreComplete)?;
        (j, anchor) = session.advance(
            &parts,
            &j,
            anchor,
            Operation::RestoreComplete,
            Evidence::RestoreReadback(actual),
        )?;
    }
    if j.phase() != Phase::Complete {
        return Err(Err::State);
    }
    let (req, mut stream) =
        session.exchange(&j, anchor, Operation::Current, Purpose::Completion, None)?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let receipt: [u8; RECEIPT_BYTES] = wire::read_result(&mut stream, RECEIPT_BYTES)
        .map_err(|_| Err::Io)?
        .try_into()
        .map_err(|_| Err::Integrity)?;
    let (checkpoint, _) = verify_fresh_install(
        &receipt,
        &keys.authority,
        &plan,
        &j,
        anchor,
        req.nonce,
        target,
        observe(&j, false),
        image.bytes,
        &parts.header()?,
    )
    .map_err(|_| Err::Denied)?;
    let next = LocalRecord {
        checkpoint,
        receipt,
    };
    write_local(Some(&old), &next)?;
    Ok(())
}
#[cfg(feature = "transient4-runtime-test")]
#[optimize(size)]
pub(super) fn retain_link() {
    std::hint::black_box(restore_new_main as *const ());
}
