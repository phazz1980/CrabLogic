use crab_update::engine::{Flash, FlashError as E};
use esp_idf_svc::sys as s;
use std::{ffi::CStr, ptr};

#[path = "journal.rs"]
mod journal;

#[derive(Clone, Copy)]
pub enum Layout {
    Ota8,
    Ota16,
}

pub struct CoreFlash {
    layout: Layout,
    part: *const s::esp_partition_t,
    handle: Option<s::esp_ota_handle_t>,
    size: u32,
    written: u32,
    verified: bool,
    selected: bool,
    self_test_ok: bool,
}

fn ok(code: i32) -> Result<(), E> {
    if code == s::ESP_OK {
        Ok(())
    } else {
        Err(E::Io)
    }
}

impl CoreFlash {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            part: ptr::null(),
            handle: None,
            size: 0,
            written: 0,
            verified: false,
            selected: false,
            self_test_ok: false,
        }
    }

    /// Call only after the application's local startup checks have passed.
    pub fn record_local_self_test(&mut self, passed: bool) {
        self.self_test_ok = passed;
    }

    /// Factory/USB provisioning only. The caller must authenticate the factory operation
    /// and supply the sequence and epoch of the installed, trusted image.
    pub fn provision_factory(&mut self, sequence: u64, epoch: u32) -> Result<(), E> {
        if sequence == 0 || journal::Journal::load_optional()?.is_some() {
            return Err(E::Invalid);
        }
        self.layout_check()?;
        let j = journal::Journal {
            sequence,
            epoch,
            ..Default::default()
        };
        j.save()
    }

    fn layout_check(&self) -> Result<(*const s::esp_partition_t, *const s::esp_partition_t), E> {
        let (capacity, slot_size, second) = match self.layout {
            Layout::Ota8 => (0x800000, 0x280000, 0x290000),
            Layout::Ota16 => (0x1000000, 0x300000, 0x310000),
        };
        let mut physical = 0;
        let mut configured = 0;
        unsafe {
            ok(s::esp_flash_get_physical_size(
                ptr::null_mut(),
                &mut physical,
            ))?;
            ok(s::esp_flash_get_size(ptr::null_mut(), &mut configured))?;
        }
        if physical != capacity || configured != capacity {
            return Err(E::Invalid);
        }
        let lookup = |ty: u32, sub: u32, label: &CStr, addr: u32, size: u32| {
            let p = unsafe { s::esp_partition_find_first(ty, sub, label.as_ptr()) };
            if p.is_null() {
                return Err(E::Invalid);
            }
            let v = unsafe { &*p };
            if v.address != addr || v.size != size || v.readonly {
                return Err(E::Invalid);
            }
            Ok(p)
        };
        let a = lookup(0, 16, c"ota_0", 0x10000, slot_size)?;
        let b = lookup(0, 17, c"ota_1", second, slot_size)?;
        lookup(1, 0, c"otadata", second + slot_size, 0x2000)?;
        lookup(0x42, 0, c"sysmeta", second + slot_size + 0x2000, 0x4000)?;
        lookup(
            0x41,
            0,
            c"sysmod",
            second + slot_size + 0x6000,
            match self.layout {
                Layout::Ota8 => 0xe0000,
                Layout::Ota16 => 0x2e0000,
            },
        )?;
        let c6 = cfg!(chip = "esp32c6");
        let crab_size = match (self.layout, c6) {
            (Layout::Ota8, false) => 0x1fa000,
            (Layout::Ota8, true) => 0x1e9000,
            (Layout::Ota16, false) => 0x1e0000,
            (Layout::Ota16, true) => 0x16f000,
        };
        let crab_addr = second
            + slot_size
            + 0x6000
            + match self.layout {
                Layout::Ota8 => 0xe0000,
                Layout::Ota16 => 0x2e0000,
            };
        lookup(0x40, 0, c"crabmod", crab_addr, crab_size)?;
        lookup(1, 2, c"nvs", 0x9000, 0x6000)?;
        lookup(1, 1, c"phy_init", 0xf000, 0x1000)?;
        lookup(1, 3, c"coredump", capacity - 0x10000, 0x10000)?;
        if c6 {
            lookup(1, 0x81, c"zb_storage", capacity - 0x21000, 0x10000)?;
            lookup(1, 0x81, c"zb_fct", capacity - 0x11000, 0x1000)?;
        }
        if let Layout::Ota16 = self.layout {
            lookup(
                0x43,
                0,
                c"reserved",
                crab_addr + crab_size,
                if c6 { 0x57a000 } else { 0x51a000 },
            )?;
        }
        let running = unsafe { s::esp_ota_get_running_partition() };
        let boot = unsafe { s::esp_ota_get_boot_partition() };
        if running.is_null() || boot != running {
            return Err(E::Busy);
        }
        let inactive = if running == a {
            b
        } else if running == b {
            a
        } else {
            return Err(E::Invalid);
        };
        if unsafe { s::esp_ota_get_next_update_partition(running) } != inactive {
            return Err(E::Invalid);
        }
        let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
        unsafe {
            ok(s::esp_ota_get_state_partition(running, &mut state))?;
        }
        if state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID {
            return Err(E::Busy);
        }
        Ok((running, inactive))
    }

    fn range(&self, id: &str, offset: u32, len: usize) -> Result<(), E> {
        if id != "core"
            || self.part.is_null()
            || len > u32::MAX as usize
            || offset
                .checked_add(len as u32)
                .filter(|n| *n <= self.size)
                .is_none()
        {
            return Err(E::Invalid);
        }
        Ok(())
    }
}

impl Drop for CoreFlash {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            unsafe {
                s::esp_ota_abort(handle);
            }
        }
    }
}

impl Flash for CoreFlash {
    fn confirmed(&mut self) -> Result<Option<(u64, u32)>, E> {
        let j = journal::Journal::load()?;
        Ok(Some((j.sequence, j.epoch)))
    }

    fn begin(&mut self, id: &str, size: u32) -> Result<(), E> {
        if id != "core" || size == 0 || size % 16 != 0 {
            return Err(E::Invalid);
        }
        if self.handle.is_some() || self.verified || self.selected {
            return Err(E::Busy);
        }
        if self.pending()?.is_some() {
            return Err(E::Busy);
        }
        let (_, part) = self.layout_check()?;
        if size > unsafe { (*part).size } {
            return Err(E::NoSpace);
        }
        let mut h = 0;
        let result = unsafe { s::esp_ota_begin(part, size as usize, &mut h) };
        if result != s::ESP_OK {
            // IDF 5.3.3 assigns the handle before erasing the partition.
            if h != 0 {
                unsafe {
                    s::esp_ota_abort(h);
                }
            }
            return Err(E::Io);
        }
        self.part = part;
        self.handle = Some(h);
        self.size = size;
        self.written = 0;
        Ok(())
    }

    fn write(&mut self, id: &str, offset: u32, data: &[u8]) -> Result<(), E> {
        self.range(id, offset, data.len())?;
        // IDF buffers partial encrypted blocks until the next write or ota_end.
        // Require aligned chunks so readback always observes the complete write.
        if offset != self.written || data.is_empty() || data.len() % 16 != 0 {
            return Err(E::Invalid);
        }
        let h = self.handle.ok_or(E::Invalid)?;
        unsafe {
            ok(s::esp_ota_write(h, data.as_ptr().cast(), data.len()))?;
        }
        self.written += data.len() as u32;
        Ok(())
    }

    fn read(&mut self, id: &str, offset: u32, out: &mut [u8]) -> Result<(), E> {
        self.range(id, offset, out.len())?;
        if offset as u64 + out.len() as u64 > self.written as u64 {
            return Err(E::Invalid);
        }
        unsafe {
            ok(s::esp_partition_read(
                self.part,
                offset as usize,
                out.as_mut_ptr().cast(),
                out.len(),
            ))
        }
    }

    fn finish(&mut self, id: &str) -> Result<(), E> {
        if id != "core" || self.written != self.size {
            return Err(E::Invalid);
        }
        let h = self.handle.take().ok_or(E::Invalid)?;
        unsafe {
            ok(s::esp_ota_end(h))?;
        }
        self.verified = true;
        Ok(())
    }

    fn activate(&mut self, sequence: u64, security_epoch: u32) -> Result<(), E> {
        if !self.verified || self.selected {
            return Err(E::Invalid);
        }
        let (_, inactive) = self.layout_check()?;
        if inactive != self.part {
            return Err(E::Invalid);
        }
        let mut j = journal::Journal::load()?;
        if j.address != 0 {
            return Err(E::Busy);
        }
        if sequence <= j.sequence || security_epoch < j.epoch {
            return Err(E::Invalid);
        }
        j.address = unsafe { (*self.part).address };
        j.hash = journal::hash(self.part)?;
        j.candidate_sequence = sequence;
        j.candidate_epoch = security_epoch;
        j.save()?;
        unsafe {
            ok(s::esp_ota_set_boot_partition(self.part))?;
        }
        self.selected = true;
        Ok(())
    }

    fn pending(&mut self) -> Result<Option<(u64, u32)>, E> {
        let mut j = journal::Journal::load()?;
        if j.address == 0 {
            return Ok(None);
        }
        let running = unsafe { s::esp_ota_get_running_partition() };
        let boot = unsafe { s::esp_ota_get_boot_partition() };
        if running.is_null() || boot.is_null() {
            return Err(E::Invalid);
        }
        if unsafe { (*running).address } != j.address {
            if running != boot {
                return Err(E::Busy);
            }
            j.clear_candidate();
            j.save()?;
            return Ok(None);
        }
        if boot != running {
            return Err(E::Busy);
        }
        if journal::hash(running)? != j.hash {
            return Err(E::Invalid);
        }
        let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
        unsafe {
            ok(s::esp_ota_get_state_partition(running, &mut state))?;
        }
        if state != s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY
            && state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID
        {
            return Err(E::Invalid);
        }
        Ok(Some((j.candidate_sequence, j.candidate_epoch)))
    }

    fn health(&mut self) -> Result<bool, E> {
        Ok(self.pending()?.is_some() && self.self_test_ok)
    }

    fn confirm(&mut self) -> Result<(), E> {
        if !self.self_test_ok || self.pending()?.is_none() {
            return Err(E::Invalid);
        }
        let mut j = journal::Journal::load()?;
        let running = unsafe { s::esp_ota_get_running_partition() };
        let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
        unsafe {
            ok(s::esp_ota_get_state_partition(running, &mut state))?;
            if state == s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
                ok(s::esp_ota_mark_app_valid_cancel_rollback())?;
            } else if state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID {
                return Err(E::Invalid);
            }
        }
        j.sequence = j.candidate_sequence;
        j.epoch = j.candidate_epoch;
        j.clear_candidate();
        j.save()
    }

    fn rollback(&mut self) -> Result<(), E> {
        if self.pending()?.is_none() {
            return Err(E::Invalid);
        }
        let running = unsafe { s::esp_ota_get_running_partition() };
        let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
        unsafe {
            ok(s::esp_ota_get_state_partition(running, &mut state))?;
            if state != s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY
                || !s::esp_ota_check_rollback_is_possible()
            {
                return Err(E::Invalid);
            }
            ok(s::esp_ota_mark_app_invalid_rollback_and_reboot())
        }
    }

    fn discard(&mut self) -> Result<(), E> {
        if self.selected {
            return Err(E::Busy);
        }
        let result = if let Some(h) = self.handle.take() {
            unsafe { ok(s::esp_ota_abort(h)) }
        } else {
            Ok(())
        };
        self.part = ptr::null();
        self.size = 0;
        self.written = 0;
        self.verified = false;
        result
    }
}

#[inline(never)]
pub fn link_probe() {
    // Retain the callable receiver and its verifier without starting it.
    std::hint::black_box(crate::usb_bridge::serve_one as *const ());
}
