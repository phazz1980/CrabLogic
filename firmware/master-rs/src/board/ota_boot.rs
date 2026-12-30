//! Actual optional production Complete boot provider for exact C6 transient4.
//! No lab private material embedded; credentials come from dedicated NVS.
//! Pending or corrupt transactions fail closed. Authenticated OTA worker
//! and migration enrollment are separate, never a legacy fallback.
use crab_master_rs::storage::{
    extents::{Access, Address, Authority, Region, Role, Stamp},
    SECTOR,
};
use crab_update::{
    lease_guard::{self, Geometry, Lease, MainObservation, Target},
    provision::{Provision, MAX_PROVISION},
    recovery::Journal,
    recovery_journal::{Anchor, RecordSlot, RECORD_BYTES},
};
use esp_idf_svc::sys as s;
use sha2::{Digest, Sha256};
use std::{
    ffi::CStr,
    ptr,
    sync::{Mutex, MutexGuard},
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Err {
    Layout,
    Bounds,
    Io,
    Unprovisioned,
    Denied,
    Integrity,
    State,
}
#[optimize(size)]
fn ok(code: i32) -> Result<(), Err> {
    if code == s::ESP_OK {
        Ok(())
    } else {
        Err(Err::Io)
    }
}
static LOCK: Mutex<()> = Mutex::new(());
#[derive(Clone, Copy)]
struct Part(*const s::esp_partition_t);
impl Part {
    // All descriptors come from validated SDK iterator and live through app.
    #[optimize(size)]
    fn size(self) -> usize {
        unsafe { (*self.0).size as usize }
    }
    #[optimize(size)]
    fn address(self) -> u32 {
        unsafe { (*self.0).address }
    }
    #[optimize(size)]
    fn write(self, at: usize, data: &[u8], min: usize) -> Result<(), Err> {
        self.range(at, data.len(), min)?;
        ok(unsafe { s::esp_partition_write(self.0, at, data.as_ptr().cast(), data.len()) })
    }
    #[optimize(size)]
    fn erase(self, at: usize, len: usize, min: usize) -> Result<(), Err> {
        self.range(at, len, min)?;
        if at & (SECTOR - 1) != 0 || len & (SECTOR - 1) != 0 {
            return Err(Err::Bounds);
        }
        ok(unsafe { s::esp_partition_erase_range(self.0, at, len) })
    }
    #[optimize(size)]
    fn range(self, at: usize, len: usize, min: usize) -> Result<(), Err> {
        if len == 0 || at < min || at.checked_add(len).is_none_or(|end| end > self.size()) {
            return Err(Err::Bounds);
        }
        Ok(())
    }
    #[optimize(size)]
    fn read(self, at: usize, out: &mut [u8], min: usize) -> Result<(), Err> {
        self.range(at, out.len(), min)?;
        ok(unsafe { s::esp_partition_read(self.0, at, out.as_mut_ptr().cast(), out.len()) })
    }
}
const TABLE_SHA: [u8; 32] = [
    0x4e, 0x8b, 0x3, 0x92, 0x66, 0xd, 0xe7, 0x95, 0xec, 0xbd, 0x6a, 0xdd, 0x2b, 0xdc, 0xb8, 0xa0,
    0x71, 0x31, 0x9d, 0x60, 0xb1, 0x9d, 0x30, 0x8e, 0x7d, 0x7b, 0x50, 0xfe, 0xf2, 0x29, 0xbf, 0x7c,
];
const EXPECTED: [(&CStr, u32, u32, u32, u32); 12] = [
    (c"nvs", 1, 2, 0x9000, 0x6000),
    (c"phy_init", 1, 1, 0xf000, 0x1000),
    (c"ota_0", 0, 16, 0x10000, 0x260000),
    (c"ota_1", 0, 17, 0x270000, 0xc0000),
    (c"otadata", 1, 0, 0x330000, 0x2000),
    (c"ota_jrn_a", 0x42, 1, 0x332000, 0x1000),
    (c"ota_jrn_b", 0x42, 2, 0x333000, 0x1000),
    (c"ota_anchor", 1, 2, 0x334000, 0x6000),
    (c"crabmod", 0x40, 0, 0x33a000, 0xa5000),
    (c"zb_storage", 1, 0x81, 0x3df000, 0x10000),
    (c"zb_fct", 1, 0x81, 0x3ef000, 0x1000),
    (c"coredump", 1, 3, 0x3f0000, 0x10000),
];
struct Parts {
    all: [Part; 12],
}
impl Parts {
    #[inline(never)]
    #[optimize(size)]
    fn discover() -> Result<Self, Err> {
        let mut physical = 0;
        let mut configured = 0;
        ok(unsafe { s::esp_flash_get_physical_size(ptr::null_mut(), &mut physical) })?;
        ok(unsafe { s::esp_flash_get_size(ptr::null_mut(), &mut configured) })?;
        if physical != 0x400000 || configured != 0x400000 || !cfg!(chip = "esp32c6") {
            return Err(Err::Layout);
        }
        // Exact candidate table bytes (all raw flags and SDK MD5). The
        // SDK's decoded encrypted flag can be normalized, so also hash raw
        // table before trusting descriptors. No other raw flash access.
        let mut table = vec![0u8; 3072];
        ok(unsafe {
            s::esp_flash_read(
                ptr::null_mut(),
                table.as_mut_ptr().cast(),
                0x8000,
                table.len() as u32,
            )
        })?;
        let actual: [u8; 32] = Sha256::digest(&table).into();
        if actual != TABLE_SHA {
            return Err(Err::Layout);
        }
        let mut all = [Part(ptr::null()); 12];
        let mut i = unsafe { s::esp_partition_find(255, 255, ptr::null()) };
        let result = (|| {
            while !i.is_null() {
                let p = unsafe { s::esp_partition_get(i) };
                if p.is_null() {
                    return Err(Err::Layout);
                }
                let v = unsafe { &*p };
                // Bound label by its fixed-size SDK array before CStr.
                let n = v.label.iter().position(|b| *b == 0).ok_or(Err::Layout)?;
                let label = unsafe { std::slice::from_raw_parts(v.label.as_ptr().cast::<u8>(), n) };
                let index = EXPECTED
                    .iter()
                    .position(|(name, ty, sub, addr, size)| {
                        name.to_bytes() == label
                            && *ty == v.type_
                            && *sub == v.subtype
                            && *addr == v.address
                            && *size == v.size
                    })
                    .ok_or(Err::Layout)?;
                // Flash encryption sets all app descriptors encrypted in IDF
                // partition.c; this plaintext probe must reject, not disable it.
                if !all[index].0.is_null()
                    || v.encrypted
                    || v.readonly
                    || v.erase_size != SECTOR as u32
                    || v.flash_chip != unsafe { s::esp_flash_default_chip }
                {
                    return Err(Err::Layout);
                }
                all[index] = Part(p);
                i = unsafe { s::esp_partition_next(i) };
            }
            if all.iter().any(|p| p.0.is_null()) {
                return Err(Err::Layout);
            }
            Ok(Self { all })
        })();
        unsafe {
            s::esp_partition_iterator_release(i);
        }
        result
    }
    #[optimize(size)]
    fn current_main(&self) -> Result<(), Err> {
        if unsafe { s::esp_ota_get_running_partition() } != self.all[2].0 {
            return Err(Err::State);
        }
        // Check real active, CRC-valid otadata (not SDK fallback getter).
        let mut records = [s::esp_ota_select_entry_t {
            ota_seq: 0,
            seq_label: [0; 20],
            ota_state: 0,
            crc: 0,
        }; 2];
        for (i, r) in records.iter_mut().enumerate() {
            let mut raw = [0u8; 32];
            self.all[4].read(i * SECTOR, &mut raw, 0)?;
            r.ota_seq = u32::from_le_bytes(raw[..4].try_into().map_err(|_| Err::Integrity)?);
            r.seq_label.copy_from_slice(&raw[4..24]);
            r.ota_state = u32::from_le_bytes(raw[24..28].try_into().map_err(|_| Err::Integrity)?);
            r.crc = u32::from_le_bytes(raw[28..32].try_into().map_err(|_| Err::Integrity)?);
        }
        let active = unsafe { s::bootloader_common_get_active_otadata(records.as_mut_ptr()) };
        let r = records
            .get(usize::try_from(active).map_err(|_| Err::State)?)
            .ok_or(Err::State)?;
        if !unsafe { s::bootloader_common_ota_select_valid(r) }
            || r.ota_seq == 0
            || (r.ota_seq - 1) % 2 != 0
            || r.ota_state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID
        {
            return Err(Err::State);
        }
        Ok(())
    }
    #[optimize(size)]
    fn main_hash(&self, size: usize) -> Result<[u8; 32], Err> {
        self.all[2].range(0, size, 0)?;
        let mut h = Sha256::new();
        let mut b = [0; 512];
        let mut at = 0;
        while at < size {
            let n = (size - at).min(b.len());
            self.all[2].read(at, &mut b[..n], 0)?;
            h.update(&b[..n]);
            at += n;
        }
        Ok(h.finalize().into())
    }
    #[optimize(size)]
    fn header(&self) -> Result<Vec<u8>, Err> {
        let mut b = vec![0; SECTOR];
        self.all[3].read(0, &mut b, 0)?;
        Ok(b)
    }
}

const ANCHOR_BYTES: usize = 56;
#[optimize(size)]
fn decode_anchor(b: [u8; ANCHOR_BYTES]) -> Result<Anchor, Err> {
    if &b[..4] != b"CTA1"
        || b[5..8] != [0; 3]
        || crc32fast::hash(&b[..52])
            != u32::from_le_bytes(b[52..].try_into().map_err(|_| Err::Integrity)?)
    {
        return Err(Err::Integrity);
    }
    if b[4] == 0 {
        return if b[8..52].iter().all(|n| *n == 0) {
            Ok(Anchor::Empty)
        } else {
            Err(Err::Integrity)
        };
    }
    let slot = match b[4] {
        1 => RecordSlot::A,
        2 => RecordSlot::B,
        _ => return Err(Err::Integrity),
    };
    let generation = u64::from_le_bytes(b[8..16].try_into().map_err(|_| Err::Integrity)?);
    let revision = u32::from_le_bytes(b[16..20].try_into().map_err(|_| Err::Integrity)?);
    if generation == 0 {
        return Err(Err::Integrity);
    }
    Ok(Anchor::Committed {
        slot,
        generation,
        revision,
        sha256: b[20..52].try_into().map_err(|_| Err::Integrity)?,
    })
}
struct Nvs(s::nvs_handle_t);
impl Drop for Nvs {
    #[optimize(size)]
    fn drop(&mut self) {
        unsafe {
            s::nvs_close(self.0);
        }
    }
}
#[optimize(size)]
fn nvs_open(write: bool) -> Result<Nvs, Err> {
    // Missing, full, unknown-format partition is fatal; never erase or
    // manufacture Empty. This operation is behind the lab link-only gate.
    ok(unsafe { s::nvs_flash_init_partition(c"ota_anchor".as_ptr()) })?;
    let mut h = 0;
    let mode = if write {
        s::nvs_open_mode_t_NVS_READWRITE
    } else {
        s::nvs_open_mode_t_NVS_READONLY
    };
    ok(unsafe {
        s::nvs_open_from_partition(c"ota_anchor".as_ptr(), c"t4anchor".as_ptr(), mode, &mut h)
    })?;
    Ok(Nvs(h))
}
#[optimize(size)]
fn mirror_load() -> Result<Anchor, Err> {
    let h = nvs_open(false)?;
    let mut b = [0; ANCHOR_BYTES];
    let mut n = b.len();
    let rc = unsafe { s::nvs_get_blob(h.0, c"anchor".as_ptr(), b.as_mut_ptr().cast(), &mut n) };
    if rc == s::ESP_ERR_NVS_NOT_FOUND {
        return Err(Err::Unprovisioned);
    }
    ok(rc)?;
    if n != b.len() {
        return Err(Err::Integrity);
    }
    decode_anchor(b)
}
#[optimize(size)]
fn read_local() -> Result<Option<crab_update::local_completion::LocalRecord>, Err> {
    use crab_update::local_completion::{LocalRecord, LOCAL_BYTES};
    let h = nvs_open(false)?;
    let mut b = [0; LOCAL_BYTES];
    let mut n = b.len();
    let code = unsafe { s::nvs_get_blob(h.0, c"local_cp".as_ptr(), b.as_mut_ptr().cast(), &mut n) };
    if code == s::ESP_ERR_NVS_NOT_FOUND {
        return Ok(None);
    }
    ok(code)?;
    if n != b.len() {
        return Err(Err::Integrity);
    }
    LocalRecord::decode(&b)
        .map(Some)
        .map_err(|_| Err::Integrity)
}
#[optimize(size)]
fn write_local(
    expected: Option<&crab_update::local_completion::LocalRecord>,
    next: &crab_update::local_completion::LocalRecord,
) -> Result<(), Err> {
    if read_local()?.as_ref() != expected || mirror_load()? != next.checkpoint.anchor {
        return Err(Err::State);
    }
    if let Some(old) = expected {
        if next.checkpoint.boot_floor < old.checkpoint.boot_floor {
            return Err(Err::State);
        }
    }
    let b = next.encode().map_err(|_| Err::Integrity)?;
    let h = nvs_open(true)?;
    ok(unsafe { s::nvs_set_blob(h.0, c"local_cp".as_ptr(), b.as_ptr().cast(), b.len()) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    if read_local()?.as_ref() != Some(next) {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[optimize(size)]
fn verify_bootloader(bytes: u32, expected: [u8; 32]) -> Result<(), Err> {
    if bytes == 0 || bytes > 0x8000 {
        return Err(Err::Bounds);
    }
    let mut hash = Sha256::new();
    let mut b = [0u8; 512];
    let mut at = 0;
    while at < bytes {
        let n = (bytes - at).min(b.len() as u32);
        ok(unsafe { s::esp_flash_read(ptr::null_mut(), b.as_mut_ptr().cast(), at, n) })?;
        hash.update(&b[..n as usize]);
        at += n;
    }
    if <[u8; 32]>::from(hash.finalize()) != expected {
        return Err(Err::Integrity);
    }
    Ok(())
}

/// Offline C6 boot: no server, no Plan, no unsigned fallback. The
/// trusted public key and bootloader identity must be provisioned by
/// the explicit dedicated-NVS lifecycle; no embedded device identity.
struct RuntimePermit {
    lease: Lease,
    journal: Journal,
    stamp: Stamp,
}
impl Authority for RuntimePermit {
    #[optimize(size)]
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        if stamp != self.stamp {
            return false;
        }
        let (Ok(at), Ok(n)) = (u32::try_from(address.offset), u32::try_from(len)) else {
            return false;
        };
        let region = match address.region {
            Region::Permanent => lease_guard::Region::Permanent,
            Region::Leased => lease_guard::Region::Leased,
        };
        let access = match access {
            Access::Read => lease_guard::Access::Read,
            Access::Write => lease_guard::Access::Write,
            Access::Erase => lease_guard::Access::Erase,
            Access::MapXip => lease_guard::Access::MapXip,
        };
        self.lease
            .extent(&self.journal, stamp.boot_id, region, at, n, access)
            .is_ok()
    }
}
struct LockedRuntimePermit {
    permit: RuntimePermit,
    _lock: MutexGuard<'static, ()>,
}
impl Authority for LockedRuntimePermit {
    #[optimize(size)]
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        self.permit.allows(stamp, address, len, access)
    }
}
/// A prepared next offer may have been stored before an authority CAS
/// whose acknowledgement was lost. Old Complete cannot grant offline
/// execution in that case. Only a same-transaction completed offer (not
/// needed for normal execution) or no offer is permitted at boot.
#[optimize(size)]
fn no_outstanding_offer(j: &Journal) -> Result<(), Err> {
    let h = nvs_open(false)?;
    let mut n = 0usize;
    let rc = unsafe { s::nvs_get_blob(h.0, c"next_plan".as_ptr(), ptr::null_mut(), &mut n) };
    if rc == s::ESP_ERR_NVS_NOT_FOUND {
        return Ok(());
    }
    ok(rc)?;
    if n!=416&&n!=416+crab_update::mqtt_stream::ROUTE_BYTES{return Err(Err::Integrity);}
    if pending_restore::offer()?.transaction!=j.tx(){return Err(Err::State);}
    Ok(())
}
// Read-only immutable per-boot facts; no raw flash pointer or physical lease
// moves to a network thread. The scan owns the permit until actual revoke.
struct BootContext {
    provision: Provision,
    journal: Journal,
    local: crab_update::local_completion::LocalRecord,
    target: Target,
    observation: MainObservation,
    image_bytes: u32,
    header: Vec<u8>,
}
struct BootAuthorized {
    stamp: Stamp,
    authority: Box<dyn Authority>,
    context: BootContext,
}
mod live;
mod pending_link;
mod pending_restore;
pub(super) mod trusted_clock;
#[optimize(size)]
pub(crate) fn clock_ms() -> Option<u64> {
    #[cfg(feature = "transient4-production-runtime-test")]
    if !trusted_clock::managed() {
        return super::net::unix_ms();
    }
    trusted_clock::now_ms()
}
/// Physical USB requests only. These wake the worker without granting any
/// authority to update or write flash.
pub(crate) fn usb_request(line: &str) -> bool {
    trusted_clock::managed() && live::usb_request(line)
}
#[optimize(size)]
fn local_boot_authorize() -> Result<BootAuthorized, Err> {
    use crab_update::local_completion::{image_identity, verify_local};
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let provision = load_provision()?;
    // Strict allowlist of the measured rollback-valid bootloader used by
    // this candidate table. Enrolled arbitrary hashes do not bypass it.
    let expected = crab_update::manifest::digest(
        "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0",
    )
    .map_err(|_| Err::Integrity)?;
    if provision.bootloader_bytes != 22368 || provision.bootloader_sha256 != expected {
        return Err(Err::Layout);
    }
    verify_bootloader(provision.bootloader_bytes, expected)?;
    let pinned_key =
        crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(&provision.authority)
            .map_err(|_| Err::Denied)?;
    parts.current_main()?;
    let prior = read_local()?.ok_or(Err::Unprovisioned)?;
    if mirror_load()? != prior.checkpoint.anchor {
        return Err(Err::Integrity);
    }
    let Anchor::Committed { slot, .. } = prior.checkpoint.anchor else {
        return Err(Err::State);
    };
    let mut raw = Box::new([0; RECORD_BYTES]);
    parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }]
    .read(0, raw.as_mut_slice(), 0)?;
    let j = crab_update::recovery_journal::decode_anchored_record(&raw, prior.checkpoint.anchor)
        .ok_or(Err::Integrity)?;
    drop(raw);
    no_outstanding_offer(&j)?;
    let next = prior.next_boot().map_err(|_| Err::State)?;
    let (image, sequence, security_epoch) =
        image_identity(&next.receipt, &pinned_key).map_err(|_| Err::Denied)?;
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: false,
    };
    let obs = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: crab_update::preflight::Slot::A,
        active_selected: Some(crab_update::preflight::Slot::A),
        ota_state: crab_update::preflight::OtaState::Valid,
        healthy: true,
        sha256: parts.main_hash(image.bytes as usize)?,
        boot_id: next.checkpoint.boot_floor,
        sequence,
        security_epoch,
        backup: None,
    };
    let header = parts.header()?;
    let lease = verify_local(
        &next.receipt,
        &pinned_key,
        &provision.board_id(),
        &j,
        next.checkpoint,
        target,
        obs,
        image.bytes,
        &header,
    )
    .map_err(|_| Err::Denied)?;
    // Verify everything first, then commit/read back floor before exposing
    // either map; missing or failed NVS write prevents execution.
    write_local(Some(&prior), &next)?;
    let stamp = Stamp {
        generation: j.tx().generation,
        transaction: j.tx().id,
        revision: j.revision(),
        boot_id: obs.boot_id,
        role: Role::Storage,
    };
    let permit = RuntimePermit {
        lease,
        journal: j.clone(),
        stamp,
    };
    Ok(BootAuthorized {
        stamp,
        authority: Box::new(LockedRuntimePermit {
            permit,
            _lock: lock,
        }),
        context: BootContext {
            provision,
            journal: j,
            local: next,
            target,
            observation: obs,
            image_bytes: image.bytes,
            header,
        },
    })
}

#[optimize(size)]
fn load_provision() -> Result<Provision, Err> {
    ok(unsafe { s::nvs_flash_init_partition(c"ota_anchor".as_ptr()) })?;
    let mut mac = [0u8; 6];
    ok(unsafe { s::esp_read_mac(mac.as_mut_ptr(), s::esp_mac_type_t_ESP_MAC_EFUSE_FACTORY) })?;
    let mut h = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"ota_ctrl".as_ptr(),
            s::nvs_open_mode_t_NVS_READONLY,
            &mut h,
        )
    })?;
    let h = Nvs(h);
    let mut n = 0usize;
    ok(unsafe { s::nvs_get_blob(h.0, c"provision".as_ptr(), ptr::null_mut(), &mut n) })?;
    if !(1..=MAX_PROVISION).contains(&n) {
        return Err(Err::Bounds);
    }
    let mut bytes = vec![0u8; n];
    let actual = unsafe {
        s::nvs_get_blob(
            h.0,
            c"provision".as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut n,
        )
    };
    let result = if actual == s::ESP_OK && n == bytes.len() {
        Provision::decode(&bytes, mac).map_err(|_| Err::Denied)
    } else {
        Err(Err::Integrity)
    };
    bytes.fill(0);
    result
}
/// Detect any transient marker, then require exact full table and enrolled
/// authority. Unknown or partially migrated layouts never run legacy logic.
#[optimize(size)]
pub(super) fn selected() -> bool {
    unsafe {
        !s::esp_partition_find_first(
            s::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
            s::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
            c"ota_anchor".as_ptr(),
        )
        .is_null()
            || !s::esp_partition_find_first(
                0x42,
                s::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                c"ota_jrn_a".as_ptr(),
            )
            .is_null()
            || !s::esp_partition_find_first(
                0x42,
                s::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                c"ota_jrn_b".as_ptr(),
            )
            .is_null()
    }
}
#[optimize(size)]
fn boot() -> Result<(Stamp, Box<dyn Authority>), String> {
    let BootAuthorized {
        stamp,
        authority,
        context: _context,
    } = local_boot_authorize().map_err(|e| format!("authenticated OTA boot denied: {e:?}"))?;
    Ok((stamp, authority))
}
#[optimize(size)]
pub(super) fn run() {
    trusted_clock::init();
    match dispatch_pending() {
        Ok(false) => {
            let (sender, receiver) = super::ota_admission::channel();
            // Authorization executes on the scan thread. The worker receives
            // only the immutable verified context, never the storage permit.
            unsafe {
                super::run_controlled_runtime(
                    move || {
                        let BootAuthorized {
                            stamp,
                            authority,
                            context,
                        } = local_boot_authorize()
                            .map_err(|e| format!("authenticated OTA boot denied: {e:?}"))?;
                        let anchor = context.local.checkpoint.anchor;
                        let worker = Box::new(move || live::worker(context, sender));
                        Ok((stamp, anchor, authority, worker))
                    },
                    receiver,
                    true,
                )
            }
        }
        Ok(true) => {
            if clock_ms().is_none() {
                trusted_clock::pending_usb();
            }
        }
        Err(e) => {
            let _ = crate::board::usb::init();
            println!("err ota boot dispatch: {e:?}");
        }
    }
}
/// Dispatcher runs before any normal scan or logical output can be started.
/// A valid completed local receipt is the only normal-entry candidate;
/// incomplete/ambiguous old-main states remain inhibited pending resume.
#[optimize(size)]
fn dispatch_pending() -> Result<bool, Err> {
    use crab_update::recovery::Phase;
    let parts = Parts::discover()?;
    let (anchor, j) = pending_restore::record(&parts)?;
    let old = read_local()?.ok_or(Err::Unprovisioned)?;
    if j.phase() == Phase::Complete
        && old.checkpoint.anchor == anchor
        && no_outstanding_offer(&j).is_ok()
    {
        return Ok(false);
    }
    let resume_old = matches!(
        j.phase(),
        Phase::Prepared | Phase::BackupDurable | Phase::RecoveryOwned | Phase::RecoveryStaged
    ) || (j.phase() == Phase::Complete && old.checkpoint.anchor == anchor);
    let restore_new = matches!(
        j.phase(),
        Phase::MainTrial
            | Phase::MainConfirmed
            | Phase::Handoff
            | Phase::Restoring
            | Phase::Complete
    ) && old.checkpoint.anchor != anchor;
    if resume_old || restore_new {
        // Both independently authenticate before any normal scan or module I/O.
        let task = std::thread::Builder::new()
            .stack_size(48 * 1024)
            .spawn(move || {
                let _ = crate::board::usb::init();
                let result = if resume_old {
                    pending_restore::resume_old_main()
                } else {
                    pending_restore::restore_new_main()
                };
                match result {
                    Ok(()) => {
                        println!("ota signed Complete installed");
                        unsafe { s::esp_restart() }
                    }
                    Err(e) => println!("err ota pending continuation: {e:?}"),
                }
            })
            .map_err(|_| Err::State)?;
        let _ = task.join();
        return Ok(true);
    }
    Err(Err::State)
}
#[cfg(feature = "transient4-production-runtime-test")]
#[optimize(size)]
pub(crate) fn run_production_test(clock: u64, update: bool, cut: u8) {
    s::link_patches();
    match dispatch_pending() {
        Ok(false) => {}
        Ok(true) => return,
        Err(e) => {
            let _ = crate::board::usb::init();
            println!("err ota boot dispatch: {e:?}");
            return;
        }
    }
    live::set_test_cut(cut);
    let (sender, receiver) = super::ota_admission::channel();
    unsafe {
        super::run_controlled_runtime(
            move || {
                let BootAuthorized {
                    stamp,
                    authority,
                    context,
                } = local_boot_authorize()
                    .map_err(|e| format!("authenticated OTA boot denied: {e:?}"))?;
                let anchor = context.local.checkpoint.anchor;
                let worker: Box<dyn FnOnce() + Send> = Box::new(move || {
                    if !update {
                        return;
                    }
                    if let Err(e) = super::net::start_production_lab(clock) {
                        println!("err ota lab link: {e}");
                        return;
                    }
                    live::worker(context, sender);
                });
                Ok((stamp, anchor, authority, worker))
            },
            receiver,
            std::hint::black_box(false), // retain normal network services without starting them in the lab
        )
    }
}
#[cfg(feature = "transient4-runtime-test")]
#[optimize(size)]
pub(crate) fn run_usb_test() {
    live::retain_link();
    pending_link::retain_link();
    pending_restore::retain_link();
    unsafe { super::run_verified_usb_test(boot) }
}
