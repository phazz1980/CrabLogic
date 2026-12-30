//! One typed module storage facade. Normal builds retain the legacy path;
//! a verified, exclusively owned two-extent mount can be supplied only in
//! the explicit transient4-storage experiment.
use super::flash::{FlashView, PartitionFlash};
#[cfg(feature = "transient4-storage")]
use crab_master_rs::storage::{
    extents::{Access, Authority, ExtentStorage, Layout, LocatedArea, ReclaimStep, Role, Stamp},
    Flash,
};
use crab_master_rs::storage::{
    extents::{Address, Region},
    upload::Backend,
    Area, Meta, Storage, StorageError,
};
use crab_master_rs::wamr::ExecutionMode;
#[cfg(feature = "transient4-storage")]
use std::{cell::Cell, rc::Rc};

pub(super) enum BoardStorage {
    Legacy(Storage<PartitionFlash>),
    #[cfg(feature = "transient4-storage")]
    Leased(LeasedStore),
    #[cfg(feature = "transient4-storage")]
    Closed,
}
fn address_of(area: &Area) -> Address {
    Address {
        region: Region::Permanent,
        offset: area.at,
    }
}
fn permanent(at: Address) -> Option<usize> {
    (at.region == Region::Permanent).then_some(at.offset)
}

#[cfg(feature = "transient4-storage")]
struct Gate {
    stamp: Stamp,
    live: Cell<bool>,
    authority: Box<dyn Authority>,
}
#[cfg(feature = "transient4-storage")]
#[derive(Clone)]
struct GateHandle(Rc<Gate>);
#[cfg(feature = "transient4-storage")]
impl Authority for GateHandle {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        self.0.live.get()
            && self.0.stamp == stamp
            && self.0.authority.allows(stamp, address, len, access)
    }
}
#[cfg(feature = "transient4-storage")]
struct GuardedPartition {
    raw: PartitionFlash,
    gate: GateHandle,
    region: Region,
}
#[cfg(feature = "transient4-storage")]
impl GuardedPartition {
    fn allows(&self, at: usize, len: usize, access: Access) -> bool {
        self.gate.allows(
            self.gate.0.stamp,
            Address {
                region: self.region,
                offset: at,
            },
            len,
            access,
        )
    }
}
#[cfg(feature = "transient4-storage")]
impl Flash for GuardedPartition {
    fn size(&self) -> usize {
        self.raw.size()
    }
    fn read(&self, at: usize, out: &mut [u8]) -> bool {
        self.allows(at, out.len(), Access::Read) && self.raw.read(at, out)
    }
    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        self.allows(at, data.len(), Access::Write) && self.raw.write(at, data)
    }
    fn erase(&mut self, at: usize, n: usize) -> bool {
        self.allows(at, n, Access::Erase) && self.raw.erase(at, n)
    }
}
#[cfg(feature = "transient4-storage")]
pub(super) struct LeasedStore {
    store: ExtentStorage<GuardedPartition, GuardedPartition, GateHandle>,
    gate: GateHandle,
}
#[cfg(feature = "transient4-storage")]
impl LeasedStore {
    fn area(&self, at: Address) -> Option<&LocatedArea> {
        self.store.areas().iter().find(|a| a.address() == at)
    }
    fn partition(&self, region: Region) -> Option<&GuardedPartition> {
        match region {
            Region::Permanent => Some(self.store.permanent_flash()),
            Region::Leased => self.store.leased_flash(),
        }
    }
    fn no_views(&self) -> bool {
        self.store.permanent_flash().raw.no_views()
            && self.store.leased_flash().is_some_and(|p| p.raw.no_views())
    }
    unsafe fn mapped(&self, at: Address, area: &Area) -> Option<FlashView> {
        let live = self.area(at)?;
        if &live.area != area {
            return None;
        }
        self.store.mapped_extent(live).ok()?;
        let p = self.partition(at.region)?;
        if !p.allows(live.area.data_at(), live.area.meta.len, Access::MapXip) {
            return None;
        }
        unsafe { p.raw.mapped(live.area.data_at(), live.area.meta.len) }
    }
}

impl BoardStorage {
    pub(super) fn open() -> Result<Self, String> {
        Ok(Self::Legacy(Storage::open(PartitionFlash::open()?)))
    }

    /// # Safety
    /// Only the protected OTA provider may call after verifying exact
    /// signed Current, healthy measured boot, layout/bootloader/header,
    /// and taking exclusive ownership. It must keep that ownership until
    /// revoke() succeeds and both physical mapping owners are dropped.
    #[cfg(feature = "transient4-storage")]
    pub(super) unsafe fn open_leased(
        stamp: Stamp,
        authority: Box<dyn Authority>,
    ) -> Result<Self, String> {
        use esp_idf_svc::sys as s;
        if stamp.role != Role::Storage || !cfg!(chip = "esp32c6") {
            return Err("invalid C6 storage lease".into());
        }
        let gate = GateHandle(Rc::new(Gate {
            stamp,
            live: Cell::new(true),
            authority,
        }));
        for (region, offset) in [(Region::Permanent, 0), (Region::Leased, 4096)] {
            if !gate.allows(stamp, Address { region, offset }, 16, Access::Read)
                || !gate.allows(stamp, Address { region, offset }, 16, Access::MapXip)
            {
                return Err("storage lease denied".into());
            }
        }
        // Defense in depth: no map at all until exact SDK descriptors
        // and 4MiB physical geometry have been validated by caller.
        let mut physical = 0;
        if unsafe { s::esp_flash_get_physical_size(core::ptr::null_mut(), &mut physical) }
            != s::ESP_OK
            || physical != 0x400000
        {
            return Err("wrong flash size".into());
        }
        let permanent = GuardedPartition {
            raw: PartitionFlash::open_exact(0x40, 0, c"crabmod", 0x33a000, 0xa5000, 0)?,
            gate: gate.clone(),
            region: Region::Permanent,
        };
        let leased = GuardedPartition {
            raw: PartitionFlash::open_exact(0, 17, c"ota_1", 0x270000, 0xc0000, 4096)?,
            gate: gate.clone(),
            region: Region::Leased,
        };
        let store = ExtentStorage::open(
            permanent,
            Some(leased),
            gate.clone(),
            stamp,
            Layout::transient4("esp32c6").ok_or("invalid geometry")?,
        )
        .map_err(|e| format!("leased storage: {e:?}"))?;
        Ok(Self::Leased(LeasedStore { store, gate }))
    }

    /// Iterate actual records without an extra allocation in snapshots.
    #[cfg(not(feature = "transient4-storage"))]
    pub(super) fn areas(&self) -> impl Iterator<Item = (Address, &Area)> {
        let Self::Legacy(s) = self;
        s.areas().iter().map(|a| (address_of(a), a))
    }
    #[cfg(feature = "transient4-storage")]
    pub(super) fn areas(&self) -> impl Iterator<Item = (Address, &Area)> {
        let legacy = match self {
            Self::Legacy(s) => Some(s.areas().iter()),
            _ => None,
        };
        let leased = match self {
            Self::Leased(s) => Some(s.store.areas().iter()),
            _ => None,
        };
        legacy
            .into_iter()
            .flatten()
            .map(|a| (address_of(a), a))
            .chain(leased.into_iter().flatten().map(|a| (a.address(), &a.area)))
    }
    pub(super) fn winners(&self) -> impl Iterator<Item = (Address, &Area)> {
        self.areas().filter(|(_at, a)| match self {
            Self::Legacy(s) => s.find(&a.meta.name) == Some(*a),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s
                .store
                .winner(&a.meta.name)
                .is_some_and(|winner| winner.address() == *_at),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => false,
        })
    }
    /// Old info protocol remains partition-relative for a legacy store.
    /// Two-region diagnostics use absolute flash addresses; never use
    /// this number in place of typed Address for a storage operation.
    pub(super) fn diagnostic_offset(&self, at: Address) -> usize {
        match self {
            Self::Legacy(_) => at.offset,
            #[cfg(feature = "transient4-storage")]
            Self::Leased(_) => match at.region {
                Region::Permanent => 0x33a000 + at.offset,
                Region::Leased => 0x270000 + at.offset,
            },
            #[cfg(feature = "transient4-storage")]
            Self::Closed => 0,
        }
    }
    pub(super) fn area(&self, at: Address) -> Option<&Area> {
        match self {
            Self::Legacy(s) => s.area(permanent(at)?),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s.area(at).map(|a| &a.area),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => None,
        }
    }
    pub(super) fn project(&self) -> Option<(Address, &Area)> {
        match self {
            Self::Legacy(s) => s.project().map(|a| (address_of(a), a)),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s
                .store
                .winner(crab_master_rs::storage::PROJECT_AREA)
                .map(|a| (a.address(), &a.area)),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => None,
        }
    }
    pub(super) fn mark_ran(&mut self, at: Address) -> bool {
        match self {
            Self::Legacy(s) => permanent(at).is_some_and(|o| s.mark_ran(o)),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s
                .area(at)
                .cloned()
                .is_some_and(|a| s.store.mark_ran(&a).is_ok()),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => false,
        }
    }
    pub(super) fn remove(&mut self, at: Address) -> bool {
        match self {
            Self::Legacy(s) => permanent(at).is_some_and(|o| s.remove(o)),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s
                .area(at)
                .cloned()
                .is_some_and(|a| s.store.remove(&a).is_ok()),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => false,
        }
    }
    /// Explicit delete of a name, not just its selected generation. Old
    /// copies must never reappear after reboot. Remove winner last.
    pub(super) fn remove_named(&mut self, name: &str) -> bool {
        let mut locations: Vec<(Address, bool, u32)> = match self {
            Self::Legacy(s) => s
                .areas()
                .iter()
                .filter(|a| a.meta.name == name)
                .map(|a| (address_of(a), a.ran, a.gen))
                .collect(),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s
                .store
                .areas()
                .iter()
                .filter(|a| a.area.meta.name == name)
                .map(|a| (a.address(), a.area.ran, a.area.gen))
                .collect(),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => return false,
        };
        if locations.is_empty() {
            return false;
        }
        locations.sort_unstable_by_key(|(_, ran, g)| (*ran, *g));
        locations.into_iter().all(|(at, _, _)| self.remove(at))
    }
    pub(super) fn no_views(&self) -> bool {
        match self {
            Self::Legacy(s) => s.flash().no_views(),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s.no_views(),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => true,
        }
    }
    /// Only after scan/command stop and all external views are gone.
    /// Drop both root maps before a different OTA owner may use ota_1.
    #[cfg(feature = "transient4-storage")]
    pub(super) fn revoke(&mut self) -> bool {
        if !self.no_views() {
            return false;
        }
        if let Self::Leased(s) = self {
            s.gate.0.live.set(false);
            *self = Self::Closed;
        }
        true
    }
    pub(super) fn needs_reclaim(&self) -> bool {
        match self {
            Self::Legacy(_) => false,
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s.store.has_abandoned(),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => false,
        }
    }
    pub(super) fn reclaim_one(&mut self) -> bool {
        match self {
            Self::Legacy(_) => true,
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => matches!(s.store.reclaim_abandoned_next(), Ok(ReclaimStep::Idle)),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => false,
        }
    }
    pub(super) fn capacity(&self) -> usize {
        match self {
            Self::Legacy(s) => s.capacity(),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s.store.capacity(),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => 0,
        }
    }
    pub(super) fn free(&self) -> usize {
        match self {
            Self::Legacy(s) => s.free(),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s.store.free(),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => 0,
        }
    }
    pub(super) fn largest(&self) -> usize {
        match self {
            Self::Legacy(s) => s.largest(),
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => s.store.largest(),
            #[cfg(feature = "transient4-storage")]
            Self::Closed => 0,
        }
    }
    /// # Safety
    /// Retire the exact WAMR/project view before modifying its record.
    pub(super) unsafe fn mapped(&self, at: Address, area: &Area) -> Option<FlashView> {
        match self {
            Self::Legacy(s) => {
                let live = s.area(permanent(at)?)?;
                if live != area {
                    return None;
                }
                unsafe { s.flash().mapped(live.data_at(), live.meta.len) }
            }
            #[cfg(feature = "transient4-storage")]
            Self::Leased(s) => unsafe { s.mapped(at, area) },
            #[cfg(feature = "transient4-storage")]
            Self::Closed => None,
        }
    }
}

macro_rules! backend {
    ($self:expr,$method:ident $(,$arg:expr)*)=>{
        match $self{
            BoardStorage::Legacy(s)=>s.$method($($arg),*),
            #[cfg(feature="transient4-storage")]
            BoardStorage::Leased(s)=>s.store.$method($($arg),*),
            #[cfg(feature="transient4-storage")]
            BoardStorage::Closed=>Err(StorageError::Flash),
        }
    }
}
impl Backend for BoardStorage {
    fn reserve_upload(&mut self, meta: &Meta) -> Result<Address, StorageError> {
        backend!(self, reserve_upload, meta)
    }
    fn erase_upload(&mut self, at: Address, erased: usize) -> Result<(), StorageError> {
        backend!(self, erase_upload, at, erased)
    }
    fn classify_upload(&mut self, at: Address, mode: ExecutionMode) -> Result<(), StorageError> {
        backend!(self, classify_upload, at, mode)
    }
    fn write_upload(
        &mut self,
        at: Address,
        offset: usize,
        data: &[u8],
    ) -> Result<(), StorageError> {
        backend!(self, write_upload, at, offset, data)
    }
    fn commit_upload(&mut self, at: Address, meta: Meta) -> Result<(), StorageError> {
        backend!(self, commit_upload, at, meta)
    }
    fn cancel_upload(&mut self, at: Address) -> Result<(), StorageError> {
        backend!(self, cancel_upload, at)
    }
}
