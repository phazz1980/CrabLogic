//! Nondeployable linked probe only. No actual provider for protected anchor
//! or live authenticated boot is installed. No command, network or flash
//! operation is reachable from the default zero gate.
use crab_master_rs::storage::{
    extents::{
        Access, Address, Authority, ExtentStorage, Layout, Region, Restore, Role, SnapshotEntry,
        Stamp,
    },
    Flash, Meta, SECTOR,
};
use crab_update::{
    lease_guard::{self, Geometry, Lease, MainObservation, Target},
    recovery::{Backup, Evidence, Journal, Plan, Proof, Transaction},
    recovery_journal::{Anchor, DeviceStorage, RecordSlot, Store, PROGRAM_BYTES, RECORD_BYTES},
};
use esp_idf_svc::sys as s;
use sha2::{Digest, Sha256};
use std::{
    ffi::{c_void, CStr},
    ops::Range,
    ptr,
    rc::Rc,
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
    fn size(self) -> usize {
        unsafe { (*self.0).size as usize }
    }
    fn address(self) -> u32 {
        unsafe { (*self.0).address }
    }
    fn range(self, at: usize, len: usize, min: usize) -> Result<(), Err> {
        if len == 0 || at < min || at.checked_add(len).is_none_or(|end| end > self.size()) {
            return Err(Err::Bounds);
        }
        Ok(())
    }
    fn read(self, at: usize, out: &mut [u8], min: usize) -> Result<(), Err> {
        self.range(at, out.len(), min)?;
        ok(unsafe { s::esp_partition_read(self.0, at, out.as_mut_ptr().cast(), out.len()) })
    }
    fn write(self, at: usize, data: &[u8], min: usize) -> Result<(), Err> {
        self.range(at, data.len(), min)?;
        ok(unsafe { s::esp_partition_write(self.0, at, data.as_ptr().cast(), data.len()) })
    }
    fn erase(self, at: usize, len: usize, min: usize) -> Result<(), Err> {
        self.range(at, len, min)?;
        if at & (SECTOR - 1) != 0 || len & (SECTOR - 1) != 0 {
            return Err(Err::Bounds);
        }
        ok(unsafe { s::esp_partition_erase_range(self.0, at, len) })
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
    fn header(&self) -> Result<Vec<u8>, Err> {
        let mut b = vec![0; SECTOR];
        self.all[3].read(0, &mut b, 0)?;
        Ok(b)
    }
}

/// Actual platform must provide independently protected monotonic atomic
/// commit state, authenticated live boot/revision and authorization. Merely
/// having the NVS record is NOT authorization. No implementation here.
trait Protected {
    fn load(&self) -> Result<Anchor, Err>;
    fn cas(&self, expected: Anchor, next: Anchor) -> Result<bool, Err>;
    fn journal_current(&self, j: &Journal, boot_id: u64) -> Result<(), Err>;
    // Independently authenticate signed plan/transition rights before
    // granting this operation. Load-only anchor access is insufficient.
    fn permit_journal_write(&self, expected: Anchor) -> Result<(), Err>;
    fn main_observation(&self, j: &Journal) -> Result<(MainObservation, u32), Err>;
    fn permit_header_invalidate(&self, j: &Journal) -> Result<(), Err>;
    fn target(&self) -> Result<Target, Err>;
    fn permit_extent(
        &self,
        stamp: Stamp,
        address: Address,
        len: usize,
        access: Access,
    ) -> Result<(), Err>;
}
struct Unavailable;
impl Protected for Unavailable {
    fn load(&self) -> Result<Anchor, Err> {
        Err(Err::Unprovisioned)
    }
    fn cas(&self, _: Anchor, _: Anchor) -> Result<bool, Err> {
        Err(Err::Unprovisioned)
    }
    fn journal_current(&self, _: &Journal, _: u64) -> Result<(), Err> {
        Err(Err::Unprovisioned)
    }
    fn permit_journal_write(&self, _: Anchor) -> Result<(), Err> {
        Err(Err::Unprovisioned)
    }
    fn main_observation(&self, _: &Journal) -> Result<(MainObservation, u32), Err> {
        Err(Err::Unprovisioned)
    }
    fn permit_header_invalidate(&self, _: &Journal) -> Result<(), Err> {
        Err(Err::Unprovisioned)
    }
    fn target(&self) -> Result<Target, Err> {
        Err(Err::Unprovisioned)
    }
    fn permit_extent(&self, _: Stamp, _: Address, _: usize, _: Access) -> Result<(), Err> {
        Err(Err::Unprovisioned)
    }
}

const ANCHOR_BYTES: usize = 56;
fn encode_anchor(a: Anchor) -> [u8; ANCHOR_BYTES] {
    let mut b = [0; ANCHOR_BYTES];
    b[..4].copy_from_slice(b"CTA1");
    if let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = a
    {
        b[4] = match slot {
            RecordSlot::A => 1,
            RecordSlot::B => 2,
        };
        b[8..16].copy_from_slice(&generation.to_le_bytes());
        b[16..20].copy_from_slice(&revision.to_le_bytes());
        b[20..52].copy_from_slice(&sha256);
    }
    let crc = crc32fast::hash(&b[..52]);
    b[52..].copy_from_slice(&crc.to_le_bytes());
    b
}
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
    fn drop(&mut self) {
        unsafe {
            s::nvs_close(self.0);
        }
    }
}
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
fn anchor_successor(expected: Anchor, next: Anchor) -> bool {
    let Anchor::Committed {
        slot,
        generation,
        revision,
        ..
    } = next
    else {
        return false;
    };
    match expected {
        Anchor::Empty => slot == RecordSlot::A && generation > 0 && revision == 0,
        Anchor::Committed {
            slot: old_slot,
            generation: old_generation,
            revision: old_revision,
            ..
        } => {
            slot != old_slot
                && ((generation == old_generation && old_revision.checked_add(1) == Some(revision))
                    || (generation > old_generation && revision == 0))
        }
    }
}
#[inline(never)]
fn mirror_cas(expected: Anchor, next: Anchor) -> Result<bool, Err> {
    if !anchor_successor(expected, next) {
        return Err(Err::State);
    }
    if mirror_load()? != expected {
        return Ok(false);
    }
    let h = nvs_open(true)?;
    let b = encode_anchor(next);
    ok(unsafe { s::nvs_set_blob(h.0, c"anchor".as_ptr(), b.as_ptr().cast(), b.len()) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    if mirror_load()? != next {
        return Err(Err::Integrity);
    }
    Ok(true)
}
struct JournalNor<'a> {
    parts: &'a Parts,
    protected: &'a dyn Protected,
    _lock: &'a MutexGuard<'a, ()>,
}
impl JournalNor<'_> {
    fn part(&self, slot: RecordSlot) -> Part {
        self.parts.all[match slot {
            RecordSlot::A => 5,
            RecordSlot::B => 6,
        }]
    }
}
impl DeviceStorage for JournalNor<'_> {
    type Error = Err;
    fn read(&mut self, slot: RecordSlot, offset: usize, out: &mut [u8]) -> Result<(), Err> {
        self.part(slot).read(offset, out, 0)
    }
    fn erase(&mut self, slot: RecordSlot) -> Result<(), Err> {
        // Refuse to erase active slot or act with an unprovisioned anchor.
        let expected = self.anchor()?;
        self.protected.permit_journal_write(expected)?;
        if matches!(expected,Anchor::Committed{slot:active,..} if active==slot) {
            return Err(Err::Denied);
        }
        self.part(slot).erase(0, RECORD_BYTES, 0)
    }
    fn program(&mut self, slot: RecordSlot, offset: usize, data: &[u8]) -> Result<(), Err> {
        if offset & (PROGRAM_BYTES - 1) != 0 || data.len() != PROGRAM_BYTES {
            return Err(Err::Bounds);
        }
        let expected = self.anchor()?;
        self.protected.permit_journal_write(expected)?;
        if matches!(expected,Anchor::Committed{slot:active,..} if active==slot) {
            return Err(Err::Denied);
        }
        self.part(slot).write(offset, data, 0)
    }
    fn anchor(&mut self) -> Result<Anchor, Err> {
        let trusted = self.protected.load()?;
        if mirror_load()? != trusted {
            return Err(Err::Integrity);
        }
        Ok(trusted)
    }
    fn compare_anchor(&mut self, expected: Anchor, next: Anchor) -> Result<bool, Err> {
        if !anchor_successor(expected, next) {
            return Err(Err::State);
        }
        if self.anchor()? != expected {
            return Ok(false);
        }
        self.protected.permit_journal_write(expected)?;
        // Protected independent provider is authoritative. NVS mirror is
        // CRC+commit+readback only. A cut between updates fails closed;
        // it does not pretend two stores are an atomic combined record.
        if !self.protected.cas(expected, next)? {
            return Ok(false);
        }
        if !mirror_cas(expected, next)? {
            return Err(Err::Integrity);
        }
        Ok(self.anchor()? == next)
    }
}

struct LeaseAuthority<'a> {
    lease: Lease,
    journal: Journal,
    stamp: Stamp,
    provider: &'a dyn Protected,
    parts: &'a Parts,
}
impl Authority for LeaseAuthority<'_> {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        if stamp != self.stamp
            || self
                .provider
                .journal_current(&self.journal, stamp.boot_id)
                .is_err()
            || self
                .provider
                .permit_extent(stamp, address, len, access)
                .is_err()
            || self.parts.current_main().is_err()
        {
            return false;
        }
        let (region, op) = (
            match address.region {
                Region::Permanent => lease_guard::Region::Permanent,
                Region::Leased => lease_guard::Region::Leased,
            },
            match access {
                Access::Read => lease_guard::Access::Read,
                Access::Write => lease_guard::Access::Write,
                Access::Erase => lease_guard::Access::Erase,
                Access::MapXip => lease_guard::Access::MapXip,
            },
        );
        let (Ok(at), Ok(n)) = (u32::try_from(address.offset), u32::try_from(len)) else {
            return false;
        };
        self.lease
            .extent(&self.journal, stamp.boot_id, region, at, n, op)
            .is_ok()
    }
}
#[derive(Clone)]
struct SharedAuthority<'a>(Rc<LeaseAuthority<'a>>);
impl Authority for SharedAuthority<'_> {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        self.0.allows(stamp, address, len, access)
    }
}
struct Nor<'a> {
    part: Part,
    region: Region,
    authority: Rc<LeaseAuthority<'a>>,
}
impl Nor<'_> {
    fn min(&self) -> usize {
        if self.region == Region::Leased {
            SECTOR
        } else {
            0
        }
    }
    fn permit(&self, offset: usize, len: usize, access: Access) -> bool {
        self.part.range(offset, len, self.min()).is_ok()
            && self.authority.allows(
                self.authority.stamp,
                Address {
                    region: self.region,
                    offset,
                },
                len,
                access,
            )
    }
}
impl Flash for Nor<'_> {
    fn size(&self) -> usize {
        self.part.size()
    }
    fn read(&self, at: usize, out: &mut [u8]) -> bool {
        self.permit(at, out.len(), Access::Read) && self.part.read(at, out, self.min()).is_ok()
    }
    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        self.permit(at, data.len(), Access::Write) && self.part.write(at, data, self.min()).is_ok()
    }
    fn erase(&mut self, at: usize, len: usize) -> bool {
        self.permit(at, len, Access::Erase) && self.part.erase(at, len, self.min()).is_ok()
    }
}
struct Mapping {
    ptr: *const u8,
    len: usize,
    handle: s::esp_partition_mmap_handle_t,
}
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            s::esp_partition_munmap(self.handle);
        }
    }
}
impl Mapping {
    #[inline(never)]
    fn open(
        part: Part,
        region: Region,
        physical: Range<u32>,
        authority: &LeaseAuthority,
    ) -> Result<Self, Err> {
        let at = physical
            .start
            .checked_sub(part.address())
            .ok_or(Err::Bounds)? as usize;
        let len = physical
            .end
            .checked_sub(physical.start)
            .ok_or(Err::Bounds)? as usize;
        let min = if region == Region::Leased { SECTOR } else { 0 };
        part.range(at, len, min)?;
        if !authority.allows(
            authority.stamp,
            Address { region, offset: at },
            len,
            Access::MapXip,
        ) {
            return Err(Err::Denied);
        }
        let mut ptr: *const c_void = ptr::null();
        let mut handle = 0;
        ok(unsafe {
            s::esp_partition_mmap(
                part.0,
                at,
                len,
                s::esp_partition_mmap_memory_t_ESP_PARTITION_MMAP_DATA,
                &mut ptr,
                &mut handle,
            )
        })?;
        if ptr.is_null() {
            unsafe {
                s::esp_partition_munmap(handle);
            };
            return Err(Err::Io);
        }
        Ok(Self {
            ptr: ptr.cast(),
            len,
            handle,
        })
    }
    fn digest(&self) -> [u8; 32] {
        // Slice lifetime bounded by Mapping; no executable pointer returned.
        Sha256::digest(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).into()
    }
}

/// Linked only. Caller would need independently authenticated provider,
/// bootloader identity and exact board state; none is installed here.
/// The protected lock spans all actual operations, including mapping.
#[inline(never)]
fn storage_probe(
    provider: &dyn Protected,
    plan: &Plan,
    journal: &Journal,
    meta: Meta,
    body: &[u8],
    restore: Option<&SnapshotEntry>,
) -> Result<(), Err> {
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let loaded = Store::new(JournalNor {
        parts: &parts,
        protected: provider,
        _lock: &lock,
    })
    .load()
    .map_err(|_| Err::Integrity)?;
    if loaded.as_ref() != Some(journal) {
        return Err(Err::Integrity);
    }
    let (obs, running_image_bytes) = provider.main_observation(journal)?;
    let target = provider.target()?;
    provider.journal_current(journal, obs.boot_id)?;
    parts.current_main()?;
    if (obs.sha256 == plan.main_image().sha256 && running_image_bytes != plan.main_image().bytes)
        || parts.main_hash(running_image_bytes as usize)? != obs.sha256
    {
        return Err(Err::Integrity);
    }
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_partition_table_verified: true,
        ..target
    };
    let lease =
        Lease::open(journal, plan, target, obs, &parts.header()?).map_err(|_| Err::Denied)?;
    let stamp = Stamp {
        generation: journal.tx().generation,
        transaction: journal.tx().id,
        revision: journal.revision(),
        boot_id: obs.boot_id,
        role: match lease.owner() {
            lease_guard::Owner::Restore => Role::Restore,
            lease_guard::Owner::Storage => Role::Storage,
            lease_guard::Owner::Snapshot => Role::Snapshot,
        },
    };
    let authority = Rc::new(LeaseAuthority {
        lease,
        journal: journal.clone(),
        stamp,
        provider,
        parts: &parts,
    });
    let permanent = Nor {
        part: parts.all[8],
        region: Region::Permanent,
        authority: authority.clone(),
    };
    let leased = Nor {
        part: parts.all[3],
        region: Region::Leased,
        authority: authority.clone(),
    };
    let mut store = ExtentStorage::open(
        permanent,
        Some(leased),
        SharedAuthority(authority.clone()),
        stamp,
        Layout::transient4("esp32c6").ok_or(Err::Layout)?,
    )
    .map_err(|_| Err::State)?;
    if stamp.role == Role::Snapshot {
        if restore.is_some() {
            return Err(Err::Denied);
        }
    } else if let Some(entry) = restore {
        if store.begin_restore(entry).map_err(|_| Err::State)? == Restore::Reserved {
            while store.erase_next().map_err(|_| Err::Io)? {}
            for chunk in body.chunks(256) {
                store.write_next(chunk).map_err(|_| Err::Io)?;
            }
            store.commit().map_err(|_| Err::Integrity)?;
        }
    } else {
        let mode = meta.mode;
        store.begin_put_untyped(meta).map_err(|_| Err::State)?;
        while store.erase_next().map_err(|_| Err::Io)? {}
        store.select_mode(mode).map_err(|_| Err::Io)?;
        for chunk in body.chunks(256) {
            store.write_next(chunk).map_err(|_| Err::Io)?;
        }
        let area = store.commit().map_err(|_| Err::Integrity)?;
        if let Ok(range) = store.xip_extent(&area) {
            let mapping = Mapping::open(
                parts.all[if area.region == Region::Permanent {
                    8
                } else {
                    3
                }],
                area.region,
                range,
                &authority,
            )?;
            std::hint::black_box(mapping.digest());
        }
    }
    // Link the actual canonical streaming backup path, not a buffer
    // containing all module contents. No external destination in this probe.
    struct HashOnly(Sha256);
    impl crab_master_rs::storage::extents::archive::Sink for HashOnly {
        fn write_all(&mut self, bytes: &[u8]) -> bool {
            self.0.update(bytes);
            true
        }
    }
    let mut sink = HashOnly(Sha256::new());
    let n = store.write_archive(&mut sink).map_err(|_| Err::Integrity)?;
    std::hint::black_box((n, sink.0.finalize()));
    Ok(())
}
/// Runtime-owned, boot-local authorization. The exclusive supervisor
/// must close the mapping gate before committing a different journal.
/// No network/host request is made per memory access.
struct RuntimePermit {
    lease: Lease,
    journal: Journal,
    stamp: Stamp,
}
impl Authority for RuntimePermit {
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
/// Nondeployable link proof through the actual Master cold boot,
/// typed upload/swap/delete/project interface and real map revocation.
#[inline(never)]
fn runtime_probe(
    provider: &dyn Protected,
    plan: &Plan,
    journal: &Journal,
    grant: &[u8],
    pinned_key: &crab_update::lease_receipt::VerifyingKey,
    nonce: [u8; 32],
) -> Result<(), Err> {
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let anchor = provider.load()?;
    let loaded = Store::new(JournalNor {
        parts: &parts,
        protected: provider,
        _lock: &lock,
    })
    .load()
    .map_err(|_| Err::State)?;
    if loaded.as_ref() != Some(journal) {
        return Err(Err::Integrity);
    }
    let (obs, image_bytes) = provider.main_observation(journal)?;
    provider.journal_current(journal, obs.boot_id)?;
    parts.current_main()?;
    if image_bytes != plan.main_image().bytes
        || parts.main_hash(image_bytes as usize)? != obs.sha256
    {
        return Err(Err::Integrity);
    }
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_partition_table_verified: true,
        ..provider.target()?
    };
    let proof = crab_update::lease_receipt::verify_fresh(
        grant,
        pinned_key,
        plan,
        journal,
        anchor,
        obs.boot_id,
        nonce,
    )
    .map_err(|_| Err::Denied)?;
    let lease = proof
        .open_lease(anchor, plan, journal, target, obs, &parts.header()?)
        .map_err(|_| Err::Denied)?
        .into_lease();
    if lease.owner() != lease_guard::Owner::Storage {
        return Err(Err::Denied);
    }
    let stamp = Stamp {
        generation: journal.tx().generation,
        transaction: journal.tx().id,
        revision: journal.revision(),
        boot_id: obs.boot_id,
        role: Role::Storage,
    };
    for (region, offset) in [(Region::Permanent, 0), (Region::Leased, SECTOR)] {
        provider.permit_extent(stamp, Address { region, offset }, 16, Access::MapXip)?;
    }
    let permit = RuntimePermit {
        lease,
        journal: journal.clone(),
        stamp,
    };
    // SAFETY: provider and lock span the real boot and revocation path.
    // No such real provider or pinned key is installed by the link probe.
    unsafe { crate::board::probe_storage_boot(stamp, Box::new(permit)) }.map_err(|_| Err::State)
}

/// Ordinary autonomous local NVS storage, expressly not a Protected
/// implementation. One exact blob carries receipt+anchor+boot floor.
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
fn actual_board() -> Result<String, Err> {
    let mut mac = [0u8; 6];
    ok(unsafe { s::esp_read_mac(mac.as_mut_ptr(), s::esp_mac_type_t_ESP_MAC_EFUSE_FACTORY) })?;
    Ok(format!(
        "c6-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    ))
}
/// Fresh install must follow actual protected Complete confirmation and
/// independently verified flash. No fallback on local corruption.
#[inline(never)]
fn local_install_probe(
    provider: &dyn Protected,
    plan: &Plan,
    journal: &Journal,
    receipt: &[u8],
    pinned_key: &crab_update::lease_receipt::VerifyingKey,
    nonce: [u8; 32],
) -> Result<(), Err> {
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let anchor = provider.load()?;
    let loaded = Store::new(JournalNor {
        parts: &parts,
        protected: provider,
        _lock: &lock,
    })
    .load()
    .map_err(|_| Err::State)?;
    if loaded.as_ref() != Some(journal) || actual_board() != Ok(plan.board_id().to_owned()) {
        return Err(Err::Integrity);
    }
    let (obs, image_bytes) = provider.main_observation(journal)?;
    provider.journal_current(journal, obs.boot_id)?;
    parts.current_main()?;
    if parts.main_hash(image_bytes as usize)? != obs.sha256 {
        return Err(Err::Integrity);
    }
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_partition_table_verified: true,
        ..provider.target()?
    };
    let (checkpoint, _lease) = crab_update::local_completion::verify_fresh_install(
        receipt,
        pinned_key,
        plan,
        journal,
        anchor,
        nonce,
        target,
        obs,
        image_bytes,
        &parts.header()?,
    )
    .map_err(|_| Err::Denied)?;
    let next = crab_update::local_completion::LocalRecord {
        checkpoint,
        receipt: receipt.try_into().map_err(|_| Err::Integrity)?,
    };
    let old = read_local()?;
    write_local(old.as_ref(), &next)
}

/// Actual bootloader bytes compared to a separately provisioned expected
/// image from a build with safe validation flags. C6 bootloader at 0,
/// partition table begins at 0x8000. No user-data/credential access.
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
/// the actual lifecycle; this link-only probe supplies none.
#[inline(never)]
fn local_boot_probe(
    pinned_key: &crab_update::lease_receipt::VerifyingKey,
    bootloader_bytes: u32,
    bootloader_sha: [u8; 32],
) -> Result<(), Err> {
    local_boot_run(
        pinned_key,
        bootloader_bytes,
        bootloader_sha,
        |stamp, authority| unsafe { crate::board::probe_storage_boot(stamp, authority) },
    )
}

// Own the physical exclusive lock for as long as the authenticated
// lease backend is installed in the normal runtime or finite test.
struct LockedRuntimePermit {
    permit: RuntimePermit,
    _lock: MutexGuard<'static, ()>,
}
impl Authority for LockedRuntimePermit {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        self.permit.allows(stamp, address, len, access)
    }
}
fn local_boot_run(
    pinned_key: &crab_update::lease_receipt::VerifyingKey,
    bootloader_bytes: u32,
    bootloader_sha: [u8; 32],
    run: impl FnOnce(Stamp, Box<dyn Authority>) -> Result<(), String>,
) -> Result<(), Err> {
    let (stamp, authority) = local_boot_authorize(pinned_key, bootloader_bytes, bootloader_sha)?;
    run(stamp, authority).map_err(|e| {
        println!("TR4_RUNTIME_ERROR {e}");
        Err::State
    })
}
fn local_boot_authorize(
    pinned_key: &crab_update::lease_receipt::VerifyingKey,
    bootloader_bytes: u32,
    bootloader_sha: [u8; 32],
) -> Result<(Stamp, Box<dyn Authority>), Err> {
    use crab_update::local_completion::{image_identity, verify_local};
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    verify_bootloader(bootloader_bytes, bootloader_sha)?;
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
    let next = prior.next_boot().map_err(|_| Err::State)?;
    let (image, sequence, security_epoch) =
        image_identity(&next.receipt, pinned_key).map_err(|_| Err::Denied)?;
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
    let lease = verify_local(
        &next.receipt,
        pinned_key,
        &actual_board()?,
        &j,
        next.checkpoint,
        target,
        obs,
        image.bytes,
        &parts.header()?,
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
        journal: j,
        stamp,
    };
    Ok((
        stamp,
        Box::new(LockedRuntimePermit {
            permit,
            _lock: lock,
        }),
    ))
}

/// Actual header erase primitive, still unreachable from lab main.
#[inline(never)]
fn header_probe(provider: &dyn Protected, plan: &Plan, journal: &Journal) -> Result<Journal, Err> {
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let mut store = Store::new(JournalNor {
        parts: &parts,
        protected: provider,
        _lock: &lock,
    });
    if store.load().map_err(|_| Err::Integrity)?.as_ref() != Some(journal) {
        return Err(Err::State);
    }
    provider.permit_header_invalidate(journal)?;
    let (before, size) = provider.main_observation(journal)?;
    provider.journal_current(journal, before.boot_id)?;
    parts.current_main()?;
    if (before.sha256 == plan.main_image().sha256 && size != plan.main_image().bytes)
        || parts.main_hash(size as usize)? != before.sha256
    {
        return Err(Err::Integrity);
    }
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_partition_table_verified: true,
        ..provider.target()?
    };
    let intent = lease_guard::InvalidateHeader::authorize(journal, plan, target, before)
        .map_err(|_| Err::Denied)?;
    if intent.erase_range() != (parts.all[3].address()..parts.all[3].address() + SECTOR as u32) {
        return Err(Err::Bounds);
    }
    parts.all[3].erase(0, SECTOR, 0)?;
    let header = parts.header()?;
    let (after, size) = provider.main_observation(journal)?;
    provider.journal_current(journal, after.boot_id)?;
    parts.current_main()?;
    if (after.sha256 == plan.main_image().sha256 && size != plan.main_image().bytes)
        || parts.main_hash(size as usize)? != after.sha256
    {
        return Err(Err::Integrity);
    }
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_partition_table_verified: true,
        ..provider.target()?
    };
    let proof = intent
        .finish(journal, plan, target, after, &header)
        .map_err(|_| Err::State)?;
    store.advance(journal, plan, proof).map_err(|_| Err::State)
}
#[inline(never)]
fn journal_probe(
    provider: &dyn Protected,
    plan: &Plan,
    tx: Transaction,
    backup: Backup,
    expected: Option<&Journal>,
    proof: Option<Proof<Evidence>>,
) -> Result<Journal, Err> {
    let lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    let mut store = Store::new(JournalNor {
        parts: &parts,
        protected: provider,
        _lock: &lock,
    });
    let loaded = store.load().map_err(|_| Err::Integrity)?;
    match (expected, proof) {
        (Some(j), Some(p)) if loaded.as_ref() == Some(j) => {
            store.advance(j, plan, p).map_err(|_| Err::State)
        }
        (None, None) => store.begin(plan, tx, backup).map_err(|_| Err::State),
        _ => Err(Err::State),
    }
}

// BSS zero, never set; retain adapter code by opaque function pointers. No
// provider, runtime command or real plan is created, even if gate changes.
#[used]
static mut TRANSIENT4_LINK_GATE: u8 = 0;
#[inline(never)]
pub fn link_probe() {
    if unsafe { ptr::read_volatile(&raw const TRANSIENT4_LINK_GATE) } == 0 {
        return;
    }
    std::hint::black_box(storage_probe as *const ());
    std::hint::black_box(runtime_probe as *const ());
    std::hint::black_box(local_install_probe as *const ());
    std::hint::black_box(local_boot_probe as *const ());
    std::hint::black_box(journal_probe as *const ());
    std::hint::black_box(header_probe as *const ());
    std::hint::black_box(mirror_cas as *const ());
    // Retain the real Current receipt verification / guarded mount paths
    // for sizing. No receipt, trusted floor or actual key is provisioned.
    std::hint::black_box(crab_update::lease_receipt::verify_fresh as *const ());
    std::hint::black_box(crab_update::lease_receipt::verify_completed_offline as *const ());
    std::hint::black_box(crab_update::lease_receipt::CurrentProof::open_lease as *const ());
    std::hint::black_box(&Unavailable as &dyn Protected);
}
