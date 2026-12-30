//! Internal shared NVS blob. This is not a wire command or credential-export API.
use crab_master_rs::recovery_config::{Config, MAX_BLOB};
use esp_idf_svc::sys;
use std::time::Duration;

struct Handle(sys::nvs_handle_t);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            sys::nvs_close(self.0);
        }
    }
}
fn open(write: bool) -> Result<Handle, ()> {
    #[cfg(feature = "transient4-control")]
    if super::ota_boot::trusted_clock::managed() {
        if unsafe { sys::nvs_flash_init_partition(c"ota_anchor".as_ptr()) } != sys::ESP_OK {
            return Err(());
        }
        let mut h = 0;
        let mode = if write { sys::nvs_open_mode_t_NVS_READWRITE } else { sys::nvs_open_mode_t_NVS_READONLY };
        return if unsafe {
            sys::nvs_open_from_partition(c"ota_anchor".as_ptr(), c"crab_recovery".as_ptr(), mode, &mut h)
        } == sys::ESP_OK { Ok(Handle(h)) } else { Err(()) };
    }
    // Never auto-erase, including when NVS is full or from an unknown version.
    if unsafe { sys::nvs_flash_init() } != sys::ESP_OK {
        return Err(());
    }
    let mut h = 0;
    let mode = if write {
        sys::nvs_open_mode_t_NVS_READWRITE
    } else {
        sys::nvs_open_mode_t_NVS_READONLY
    };
    if unsafe { sys::nvs_open(c"crab_recovery".as_ptr(), mode, &mut h) } != sys::ESP_OK {
        return Err(());
    }
    Ok(Handle(h))
}
fn read(h: &Handle) -> Result<Option<Vec<u8>>, ()> {
    let mut size = 0;
    let err =
        unsafe { sys::nvs_get_blob(h.0, c"config".as_ptr(), core::ptr::null_mut(), &mut size) };
    if err == sys::ESP_ERR_NVS_NOT_FOUND {
        return Ok(None);
    }
    if err != sys::ESP_OK || size == 0 || size > MAX_BLOB {
        return Err(());
    }
    let mut b = vec![0u8; size];
    if unsafe { sys::nvs_get_blob(h.0, c"config".as_ptr(), b.as_mut_ptr().cast(), &mut size) }
        != sys::ESP_OK
        || size != b.len()
        || Config::decode(&b).is_none()
    {
        return Err(());
    }
    Ok(Some(b))
}

/// A caller must first prevent new user-module executions. No protocol
/// exposure: device-local only. A successful return proves NVS commit and a
/// fresh readback; actual power-cut behavior still requires hardware tests.
pub(super) fn save_snapshot() -> Result<(), ()> {
    #[cfg(feature = "transient4-production-runtime-test")]
    let h = open(false)?;
    #[cfg(not(feature = "transient4-production-runtime-test"))]
    let h = open(true)?;
    let previous = read(&h)?;
    let mut c = previous
        .as_deref()
        .map(Config::decode)
        .unwrap_or_else(|| {
            Some(Config {
                prefix: 255,
                ..Default::default()
            })
        })
        .ok_or(())?;
    super::net::recovery_snapshot(&mut c);
    if !super::mqtt::recovery_snapshot(&mut c) {
        return Err(());
    }
    // Preserve completed prior config when a project has no equivalent block.
    // Avoid writes in the no-config case; do not activate any network here.
    if !c.wifi_complete && !c.mqtt_complete {
        return Ok(());
    }
    let blob = c.encode().ok_or(())?;
    #[cfg(feature = "transient4-production-runtime-test")]
    {
        return if previous.as_deref() == Some(blob.as_slice()) {
            Ok(())
        } else {
            Err(())
        };
    }
    #[cfg(not(feature = "transient4-production-runtime-test"))]
    {
        #[cfg(feature = "transient4-control")]
        if super::ota_boot::trusted_clock::managed() {
            let mut stats: sys::nvs_stats_t = unsafe { core::mem::zeroed() };
            // Leave room for NVS garbage collection and the signed anchors.
            if unsafe { sys::nvs_get_stats(c"ota_anchor".as_ptr(), &mut stats) } != sys::ESP_OK
                || stats.free_entries < blob.len().div_ceil(32) + 34
            {
                return Err(());
            }
        }
        if previous.as_deref() != Some(blob.as_slice())
            && unsafe {
                sys::nvs_set_blob(h.0, c"config".as_ptr(), blob.as_ptr().cast(), blob.len())
            } != sys::ESP_OK
        {
            return Err(());
        }
        // Commit even if a prior failed transaction made cached bytes equal.
        if unsafe { sys::nvs_commit(h.0) } != sys::ESP_OK {
            return Err(());
        }
        drop(h);
        let reopened = open(false)?;
        if read(&reopened)?.as_deref() != Some(blob.as_slice()) {
            return Err(());
        }
        Ok(())
    }
}

/// Recovery handoff precondition. Do not select/reboot into an OTA slot if this
/// guard fails; a future coordinator must stop all module writes first.
pub(super) fn prepare() -> Result<(), ()> {
    if !super::retain::drain(Duration::from_secs(2)) {
        return Err(());
    }
    save_snapshot()
}

/// Only for the already quiesced OTA coordinator. The compact recovery
/// verifies the exact saved config without exposing credentials over wire.
#[cfg(feature = "transient4-control")]
pub(super) fn saved_config_digest() -> Result<[u8; 32], ()> {
    use sha2::{Digest, Sha256};
    let h = open(false)?;
    let mut blob = read(&h)?.ok_or(())?;
    let result = Sha256::digest(&blob).into();
    blob.fill(0);
    Ok(result)
}

#[cfg(feature = "transient4-control")]
pub(super) fn load_saved_config() -> Result<(Config, [u8; 32]), ()> {
    use sha2::{Digest, Sha256};
    let h = open(false)?;
    let mut blob = read(&h)?.ok_or(())?;
    let digest = Sha256::digest(&blob).into();
    let config = Config::decode(&blob).ok_or(());
    blob.fill(0);
    Ok((config?, digest))
}
