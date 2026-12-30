//! Dedicated synthetic hardware smoke test. Not part of release firmware.
//! Private disposable TLS credentials/requests are included only in an
//! isolated stage from explicitly provisioned lab inputs, never committed.
use crate::transient_tls_probe::{Endpoint, SdkTls};
use crab_master_rs::recovery_config::Config;
use crab_update::{
    archive_wire::{Download, Upload},
    recovery::Backup,
};
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::peripherals::Peripherals,
    sys as s,
    wifi::{AuthMethod, ClientConfiguration, Configuration, EspWifi},
};
use sha2::{Digest, Sha256};
use std::{
    ffi::CStr,
    io::{Read, Write},
    time::{Duration, Instant},
};
include!("hw_inputs.rs");

fn refuse() -> std::io::Error {
    std::io::Error::other("lab denied")
}
fn ok(code: i32) -> std::io::Result<()> {
    if code == s::ESP_OK {
        Ok(())
    } else {
        Err(refuse())
    }
}
fn read_cfg() -> std::io::Result<Config> {
    ok(unsafe { s::nvs_flash_init() })?;
    let mut handle = 0;
    ok(unsafe {
        s::nvs_open(
            c"crab_recovery".as_ptr(),
            s::nvs_open_mode_t_NVS_READONLY,
            &mut handle,
        )
    })?;
    let mut bytes = [0u8; 512];
    let mut size = bytes.len();
    let result = unsafe {
        s::nvs_get_blob(
            handle,
            c"config".as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut size,
        )
    };
    unsafe { s::nvs_close(handle) };
    ok(result)?;
    let config = Config::decode(bytes.get(..size).ok_or_else(refuse)?).ok_or_else(refuse);
    bytes.fill(0);
    config
}
pub fn run() -> std::io::Result<()> {
    let mut mac = [0u8; 6];
    ok(unsafe { s::esp_read_mac(mac.as_mut_ptr(), s::esp_mac_type_t_ESP_MAC_EFUSE_FACTORY) })?;
    if mac != LAB_MAC {
        return Err(refuse());
    }
    let cfg = read_cfg()?;
    if !cfg.wifi_complete || cfg.wifi_mode & 1 == 0 || cfg.prefix != 255 {
        return Err(refuse());
    }
    // No export of Wi-Fi credentials: use existing config on the MCU.
    // Wi-Fi driver NVS disabled; force settings into RAM.
    unsafe { s::esp_log_level_set(c"wifi".as_ptr(), s::esp_log_level_t_ESP_LOG_NONE) };
    let peripheral = Peripherals::take().map_err(|_| refuse())?;
    let sysloop = EspSystemEventLoop::take().map_err(|_| refuse())?;
    let mut wifi = EspWifi::new(peripheral.modem, sysloop, None).map_err(|_| refuse())?;
    ok(unsafe { s::esp_wifi_set_storage(s::wifi_storage_t_WIFI_STORAGE_RAM) })?;
    let wifi_cfg = Configuration::Client(ClientConfiguration {
        ssid: cfg.ssid.as_str().try_into().map_err(|_| refuse())?,
        password: cfg.password.as_str().try_into().map_err(|_| refuse())?,
        auth_method: if cfg.password.is_empty() {
            AuthMethod::None
        } else {
            AuthMethod::WPA2Personal
        },
        ..Default::default()
    });
    wifi.set_configuration(&wifi_cfg).map_err(|_| refuse())?;
    drop(wifi_cfg);
    drop(cfg);
    wifi.start().map_err(|_| refuse())?;
    wifi.connect().map_err(|_| refuse())?;
    let start = Instant::now();
    loop {
        let ip = wifi.sta_netif().get_ip_info().map_err(|_| refuse())?.ip;
        if !ip.is_unspecified() {
            break;
        }
        if start.elapsed() > Duration::from_secs(30) {
            return Err(refuse());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::println!("TR4_SDK_WIFI_OK");
    // Synthetic lab certificates have two-day lifetime; this compile-time
    // trusted lab clock is for this disposable test only. Production must
    // establish trusted time before TLS certificate validation.
    let tv = s::timeval {
        tv_sec: LAB_TIME as _,
        tv_usec: 0,
    };
    if unsafe { s::settimeofday(&tv, std::ptr::null()) } != 0 {
        return Err(refuse());
    }
    let endpoint = Endpoint {
        host: CStr::from_bytes_with_nul(LAB_HOST).map_err(|_| refuse())?,
        server_name: c"localhost",
        port: 4042,
        ca: CStr::from_bytes_with_nul(CA).map_err(|_| refuse())?,
        certificate: CStr::from_bytes_with_nul(CERT).map_err(|_| refuse())?,
        private_key: CStr::from_bytes_with_nul(KEY).map_err(|_| refuse())?,
    };
    let backup = Backup {
        bytes: DATA.len() as u32,
        sha256: Sha256::digest(DATA).into(),
    };
    let mut up = Upload::begin(SdkTls::connect(&endpoint)?, REQ0, backup)?;
    for chunk in DATA.chunks(713) {
        up.write_all(chunk)?;
    }
    up.finish()?;
    std::println!("TR4_SDK_UPLOAD_OK bytes={}", DATA.len());
    for req in [REQ1, REQ2] {
        let mut down = Download::begin(SdkTls::connect(&endpoint)?, req, backup)?;
        let mut scratch = [0u8; 1024];
        let mut at = 0;
        loop {
            let n = down.read(&mut scratch)?;
            if n == 0 {
                break;
            }
            if DATA.get(at..at + n) != Some(&scratch[..n]) {
                return Err(refuse());
            }
            at += n;
        }
        down.finish()?;
        if at != DATA.len() {
            return Err(refuse());
        }
        std::println!("TR4_SDK_DOWNLOAD_OK bytes={at}");
    }
    wifi.disconnect().map_err(|_| refuse())?;
    wifi.stop().map_err(|_| refuse())?;
    std::println!("TR4_SDK_ALL_OK");
    Ok(())
}
