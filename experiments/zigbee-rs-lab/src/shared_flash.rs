//! Minimal shared async NOR flash adapter allowing two `zigbee::storage::FlashStorage`
//! instances to safely share one `esp_storage::FlashStorage` peripheral over disjoint
//! sector ranges.

use core::cell::RefCell;

use embedded_storage::nor_flash::ErrorType as BlockingErrorType;
use embedded_storage::nor_flash::NorFlash as BlockingNorFlash;
use embedded_storage::nor_flash::ReadNorFlash as BlockingReadNorFlash;
use embedded_storage_async::nor_flash::ErrorType;
use embedded_storage_async::nor_flash::NorFlash;
use embedded_storage_async::nor_flash::ReadNorFlash;
use esp_storage::FlashStorage;

pub struct SharedFlash<'a> {
    inner: &'a RefCell<FlashStorage<'static>>,
}

impl<'a> SharedFlash<'a> {
    pub fn new(inner: &'a RefCell<FlashStorage<'static>>) -> Self {
        Self { inner }
    }
}

impl ErrorType for SharedFlash<'_> {
    type Error = <FlashStorage<'static> as BlockingErrorType>::Error;
}

impl ReadNorFlash for SharedFlash<'_> {
    const READ_SIZE: usize = <FlashStorage<'static> as BlockingReadNorFlash>::READ_SIZE;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.inner.borrow_mut().read(offset, bytes)
    }

    fn capacity(&self) -> usize {
        self.inner.borrow().capacity()
    }
}

impl NorFlash for SharedFlash<'_> {
    const WRITE_SIZE: usize = <FlashStorage<'static> as BlockingNorFlash>::WRITE_SIZE;
    const ERASE_SIZE: usize = <FlashStorage<'static> as BlockingNorFlash>::ERASE_SIZE;

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.inner.borrow_mut().erase(from, to)
    }

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.inner.borrow_mut().write(offset, bytes)
    }
}
