//! The `crabmod` partition of the board: read, write and erase through ESP-IDF, and the whole
//! partition mapped into the address space so that AOT images run in place.

use core::ffi::c_void;
use std::sync::Arc;

use crab_master_rs::storage::Flash;
use esp_idf_svc::sys;

/// The custom partition type of `partitions.csv`.
const PARTITION_TYPE: sys::esp_partition_type_t = 0x40;

/// A unique SDK mapping handle. Views keep it alive, including the image
/// that WAMR executes in place and a project copy read on the I/O thread.
struct Mapping {
    base: *const u8,
    len: usize,
    handle: sys::esp_partition_mmap_handle_t,
}
// SAFETY: ESP-IDF mappings are chip-global read-only address mappings.
// FlashView creation is unsafe: the caller prevents any erase/write to
// its range until every view is retired. Reference counting guarantees
// only the final owner unmaps; it does not confer flash/lease authority.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe { sys::esp_partition_munmap(self.handle) };
    }
}

/// A range keeps its mapping alive and cannot yield a static slice.
/// It is deliberately not Clone: the WAMR instance/project reader owns
/// its exact view until execution/reading has stopped.
pub(super) struct FlashView {
    mapping: Arc<Mapping>,
    at: usize,
    len: usize,
}
impl FlashView {
    pub(super) fn as_slice(&self) -> &[u8] {
        // SAFETY: constructor checked bounds; owner keeps mapping live.
        unsafe { core::slice::from_raw_parts(self.mapping.base.add(self.at), self.len) }
    }
    pub(super) fn len(&self) -> usize {
        self.len
    }
}

pub struct PartitionFlash {
    part: *const sys::esp_partition_t,
    mapping: Arc<Mapping>,
    size: usize,
    map_start: usize,
}

impl PartitionFlash {
    pub fn open() -> Result<Self, String> {
        // SAFETY: the name is NUL-terminated; the returned record lives as long as the firmware.
        let part = unsafe {
            sys::esp_partition_find_first(
                PARTITION_TYPE,
                sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                c"crabmod".as_ptr(),
            )
        };
        if part.is_null() {
            return Err(
                "в таблице разделов нет раздела crabmod: прошейте плату вместе с partitions.csv"
                    .to_owned(),
            );
        }
        // A stock/legacy runtime must not mount only the permanent portion
        // of a transient layout. That could run an incomplete project or
        // mutate an in-progress restore. No provider means fail closed.
        let managed = unsafe {
            !sys::esp_partition_find_first(
                sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
                sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                c"ota_anchor".as_ptr(),
            )
            .is_null()
                || !sys::esp_partition_find_first(
                    0x42,
                    sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                    c"ota_jrn_a".as_ptr(),
                )
                .is_null()
                || !sys::esp_partition_find_first(
                    0x42,
                    sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                    c"ota_jrn_b".as_ptr(),
                )
                .is_null()
        };
        let desc = unsafe { &*part };
        if crab_master_rs::storage::extents::requires_leased_mount(
            desc.address,
            desc.size as usize,
            managed,
        ) {
            return Err(
                "transient OTA layout requires authenticated leased storage; legacy mount refused"
                    .into(),
            );
        }
        Self::map(part, 0)
    }

    /// Map an independently validated descriptor. No implicit search or
    /// fallback. Bounds checks and the mapping start exclude the OTA guard.
    #[cfg(feature = "transient4-storage")]
    pub(super) fn open_exact(
        ty: sys::esp_partition_type_t,
        subtype: sys::esp_partition_subtype_t,
        label: &core::ffi::CStr,
        address: u32,
        size: usize,
        min: usize,
    ) -> Result<Self, String> {
        let part = unsafe { sys::esp_partition_find_first(ty, subtype, label.as_ptr()) };
        if part.is_null() {
            return Err("missing leased partition".into());
        }
        let p = unsafe { &*part };
        if p.address != address
            || p.size as usize != size
            || p.encrypted
            || p.readonly
            || p.erase_size != 4096
            || p.flash_chip != unsafe { sys::esp_flash_default_chip }
        {
            return Err("unexpected leased partition descriptor".into());
        }
        Self::map(part, min)
    }

    fn map(part: *const sys::esp_partition_t, map_start: usize) -> Result<Self, String> {
        let size = unsafe { (*part).size } as usize;
        let mapped_size = size
            .checked_sub(map_start)
            .filter(|n| *n > 0)
            .ok_or_else(|| "invalid flash mapping range".to_owned())?;
        let mut base: *const c_void = core::ptr::null_mut();
        let mut handle: sys::esp_partition_mmap_handle_t = 0;
        let err = unsafe {
            sys::esp_partition_mmap(
                part,
                map_start,
                mapped_size,
                sys::esp_partition_mmap_memory_t_ESP_PARTITION_MMAP_DATA,
                &mut base,
                &mut handle,
            )
        };
        if err != sys::ESP_OK || base.is_null() {
            if err == sys::ESP_OK {
                unsafe { sys::esp_partition_munmap(handle) };
            }
            return Err(format!("flash mapping failed ({err})"));
        }
        Ok(Self {
            part,
            mapping: Arc::new(Mapping {
                base: base.cast(),
                len: mapped_size,
                handle,
            }),
            size,
            map_start,
        })
    }

    /// The bytes of the partition as the CPU sees them.
    ///
    /// # Safety
    /// No erase or write of the range until the view has been dropped.
    /// In particular the running AOT instance and any project reader
    /// must be retired before the area is reused.
    pub(super) unsafe fn mapped(&self, at: usize, len: usize) -> Option<FlashView> {
        let at = at.checked_sub(self.map_start)?;
        (len != 0 && at.checked_add(len)? <= self.mapping.len).then(|| FlashView {
            mapping: Arc::clone(&self.mapping),
            at,
            len,
        })
    }

    /// No external/WAMR/project view may still hold the shared map.
    pub(super) fn no_views(&self) -> bool {
        Arc::strong_count(&self.mapping) == 1
    }

    fn inside(&self, at: usize, len: usize) -> bool {
        at >= self.map_start && at.checked_add(len).is_some_and(|end| end <= self.size)
    }
}

impl Flash for PartitionFlash {
    fn size(&self) -> usize {
        self.size
    }

    fn read(&self, at: usize, buf: &mut [u8]) -> bool {
        self.inside(at, buf.len())
            // SAFETY: the range is inside the partition and `buf` is writable.
            && unsafe { sys::esp_partition_read(self.part, at, buf.as_mut_ptr().cast(), buf.len()) }
                == sys::ESP_OK
    }

    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        self.inside(at, data.len())
            // SAFETY: the range is inside the partition.
            && unsafe { sys::esp_partition_write(self.part, at, data.as_ptr().cast(), data.len()) }
                == sys::ESP_OK
    }

    fn erase(&mut self, at: usize, len: usize) -> bool {
        self.inside(at, len)
            // SAFETY: the range is inside the partition.
            && unsafe { sys::esp_partition_erase_range(self.part, at, len) } == sys::ESP_OK
    }
}
