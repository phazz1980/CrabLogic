//! ESP-IDF partition flash adapter implementing `embedded_storage_async::nor_flash::NorFlash`
//! so multiple `zigbee::storage::FlashStorage` instances can persist in disjoint
//! ranges of the `zb_storage` (or custom) partition.

use embedded_storage_async::nor_flash::ErrorType;
use embedded_storage_async::nor_flash::NorFlash;
use embedded_storage_async::nor_flash::NorFlashError;
use embedded_storage_async::nor_flash::NorFlashErrorKind;
use embedded_storage_async::nor_flash::ReadNorFlash;
use esp_idf_svc::sys;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartitionFlashError {
    NotFound,
    Io(i32),
}

impl NorFlashError for PartitionFlashError {
    fn kind(&self) -> NorFlashErrorKind {
        NorFlashErrorKind::Other
    }
}

pub struct EspIdfPartitionFlash {
    part: *const sys::esp_partition_t,
}

// SAFETY: ESP-IDF partition read/write/erase functions are thread-safe.
unsafe impl Send for EspIdfPartitionFlash {}
unsafe impl Sync for EspIdfPartitionFlash {}

impl EspIdfPartitionFlash {
    /// Finds a data partition by name (e.g. `c"zb_storage"`).
    pub fn find(name: &core::ffi::CStr) -> Option<Self> {
        // SAFETY: `name` is a valid nul-terminated C string.
        let part = unsafe {
            sys::esp_partition_find_first(
                sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
                sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                name.as_ptr(),
            )
        };
        if part.is_null() {
            None
        } else {
            Some(Self { part })
        }
    }
}

impl ErrorType for EspIdfPartitionFlash {
    type Error = PartitionFlashError;
}

impl ReadNorFlash for EspIdfPartitionFlash {
    const READ_SIZE: usize = 1;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        // SAFETY: valid partition pointer and slice bounds.
        let rc = unsafe {
            sys::esp_partition_read(
                self.part,
                offset as usize,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        };
        if rc == sys::ESP_OK {
            Ok(())
        } else {
            Err(PartitionFlashError::Io(rc))
        }
    }

    fn capacity(&self) -> usize {
        // SAFETY: `self.part` is non-null from `find()`.
        unsafe { (*self.part).size as usize }
    }
}

impl NorFlash for EspIdfPartitionFlash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = 4096;

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        let len = to.saturating_sub(from);
        // SAFETY: valid partition pointer and sector-aligned range.
        let rc = unsafe { sys::esp_partition_erase_range(self.part, from as usize, len as usize) };
        if rc == sys::ESP_OK {
            Ok(())
        } else {
            Err(PartitionFlashError::Io(rc))
        }
    }

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        // SAFETY: valid partition pointer and slice bounds.
        let rc = unsafe {
            sys::esp_partition_write(
                self.part,
                offset as usize,
                bytes.as_ptr().cast(),
                bytes.len(),
            )
        };
        if rc == sys::ESP_OK {
            Ok(())
        } else {
            Err(PartitionFlashError::Io(rc))
        }
    }
}
