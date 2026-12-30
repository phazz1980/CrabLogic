use serde::Deserialize;
use std::{ffi::c_void, io};
use esp_idf_svc::sys as s;

// This namespace is never used by project blocks or application retain storage.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub board_id: String,
    pub key_id: String,
    pub key_hex: String,
    pub rng_seed_hex: String,
    pub core_version: String,
    pub core_build_id: String,
    pub profile_id: String,
    pub core_abi: u32,
    pub service_abi: u32,
    pub wifi_enabled: bool,
    pub wifi_ssid: String,
    pub wifi_password: String,
    pub wifi_dhcp: bool,
    pub wifi_ip: String,
    pub wifi_gateway: String,
    pub wifi_subnet: String,
    pub eth_enabled: bool,
    pub eth_sck: i32,
    pub eth_miso: i32,
    pub eth_mosi: i32,
    pub eth_cs: i32,
    pub eth_mac: u8,
    pub eth_dhcp: bool,
    pub eth_ip: String,
    pub eth_gateway: String,
    pub eth_subnet: String,
    pub direct_port: u16,
    pub direct_ca: String,
    pub direct_cert: String,
    pub direct_key: String,
    pub direct_peer_sha256: String,
    pub mqtt_enabled: bool,
    pub mqtt_url: String,
    pub mqtt_ca: String,
    pub mqtt_cert: String,
    pub mqtt_key: String,
    pub mqtt_client_id: String,
    // Disabled unless an installation-specific ACL scope is provisioned.
    #[serde(default)]
    pub mqtt_discovery_scope: String,
    #[serde(default)]
    pub mqtt_discovery_name: String,
    // Device identity is independent of the public release verification key.
    #[serde(default)]
    pub device_signing_key_hex: String,
}

fn failure() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "management NVS") }

struct Handle(u32);
impl Handle {
    fn open(write: bool) -> io::Result<Self> {
        let mut h = 0;
        let r = unsafe { s::nvs_open(c"crab_mgmt".as_ptr(), if write { s::nvs_open_mode_t_NVS_READWRITE } else { s::nvs_open_mode_t_NVS_READONLY }, &mut h) };
        if r != s::ESP_OK { return Err(failure()); }
        Ok(Self(h))
    }
}
impl Drop for Handle { fn drop(&mut self) { unsafe { s::nvs_close(self.0) } } }

pub fn load() -> io::Result<Config> {
    let h = Handle::open(false)?;
    let mut size = 0;
    let k = c"config".as_ptr();
    if unsafe { s::nvs_get_blob(h.0, k, std::ptr::null_mut(), &mut size) } != s::ESP_OK || size == 0 || size > 12288 { return Err(failure()); }
    let mut bytes = vec![0u8; size];
    if unsafe { s::nvs_get_blob(h.0, k, bytes.as_mut_ptr() as *mut c_void, &mut size) } != s::ESP_OK { return Err(failure()); }
    let cfg: Config = serde_json::from_slice(&bytes).map_err(|_| failure())?;
    validate(&cfg)?;
    Ok(cfg)
}

pub fn validate(cfg: &Config) -> io::Result<()> {
    let pins = crab_master_rs::eth_cfg::Pins {
        sck: cfg.eth_sck, miso: cfg.eth_miso, mosi: cfg.eth_mosi, cs: cfg.eth_cs,
    };
    if !super::net_validate::validate(
        cfg.wifi_enabled.then_some((cfg.wifi_dhcp, cfg.wifi_ip.as_str(), cfg.wifi_gateway.as_str(), cfg.wifi_subnet.as_str())),
        cfg.eth_enabled.then_some((pins, cfg.eth_dhcp, cfg.eth_ip.as_str(), cfg.eth_gateway.as_str(), cfg.eth_subnet.as_str())),
    ) { return Err(failure()); }
    if cfg.board_id.is_empty() || cfg.board_id.len() > 64 || !cfg.board_id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') || cfg.core_abi == 0 || cfg.service_abi == 0 || cfg.key_id.is_empty()
        || cfg.rng_seed_hex.len() != 64 || !cfg.rng_seed_hex.bytes().all(|c| c.is_ascii_hexdigit()) || cfg.rng_seed_hex.bytes().all(|c| c == b'0')
        || cfg.wifi_ssid.len() > 32 || cfg.wifi_password.len() > 64
        || (cfg.wifi_enabled && cfg.wifi_ssid.is_empty())
        || (cfg.direct_port != 0 && (cfg.direct_port == 4040 || cfg.direct_ca.is_empty() || cfg.direct_cert.is_empty() || cfg.direct_key.is_empty() || cfg.direct_peer_sha256.len() != 64 || !cfg.direct_peer_sha256.bytes().all(|c| c.is_ascii_hexdigit())))
        || (cfg.mqtt_enabled && (!cfg.mqtt_url.starts_with("mqtts://") || cfg.mqtt_url[8..].is_empty() || cfg.mqtt_url[8..].contains(['@','/','?','#']) || cfg.mqtt_ca.is_empty() || cfg.mqtt_cert.is_empty() || cfg.mqtt_key.is_empty() || cfg.mqtt_client_id.is_empty()))
        || [&cfg.direct_ca, &cfg.direct_cert, &cfg.direct_key, &cfg.mqtt_ca, &cfg.mqtt_cert, &cfg.mqtt_key].iter().any(|v| v.as_bytes().contains(&0)) { return Err(failure()); }
    if !cfg.mqtt_discovery_scope.is_empty() &&
        (!cfg.mqtt_enabled || crab_update::mqtt_discovery::Topics::new(&cfg.mqtt_discovery_scope).is_err()
        || cfg.mqtt_discovery_name.len() > 96
        || cfg.mqtt_discovery_name.chars().any(char::is_control)) { return Err(failure()); }
    Ok(())
}

pub fn device_key(cfg: &Config) -> io::Result<p256::ecdsa::SigningKey> {
    let device = p256::ecdsa::SigningKey::from_slice(&super::hex(&cfg.device_signing_key_hex)?)
        .map_err(|_| failure())?;
    let publisher = p256::ecdsa::VerifyingKey::from_sec1_bytes(&super::hex(&cfg.key_hex)?)
        .map_err(|_| failure())?;
    if device.verifying_key() == &publisher { return Err(failure()); }
    Ok(device)
}

pub fn save(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > 12288 { return Err(failure()); }
    let cfg: Config = serde_json::from_slice(bytes).map_err(|_| failure())?;
    validate(&cfg)?;
    let h = Handle::open(true)?;
    if unsafe { s::nvs_set_blob(h.0, c"config".as_ptr(), bytes.as_ptr().cast(), bytes.len()) } != s::ESP_OK
        || unsafe { s::nvs_commit(h.0) } != s::ESP_OK { return Err(failure()); }
    Ok(())
}

// The one-shot maintenance request is written only by trusted local provisioning.
pub fn take_maintenance() -> bool {
    let Ok(h) = Handle::open(true) else { return false; };
    let mut v = 0u8;
    if unsafe { s::nvs_get_u8(h.0, c"maintenance".as_ptr(), &mut v) } != s::ESP_OK || v != 1 { return false; }
    unsafe { s::nvs_set_u8(h.0, c"maintenance".as_ptr(), 0) == s::ESP_OK && s::nvs_commit(h.0) == s::ESP_OK }
}

pub fn request_maintenance() -> io::Result<()> {
    let h = Handle::open(true)?;
    if unsafe { s::nvs_set_u8(h.0, c"maintenance".as_ptr(), 1) } != s::ESP_OK || unsafe { s::nvs_commit(h.0) } != s::ESP_OK { return Err(failure()); }
    Ok(())
}

// Persist the next session before advertising it. Callers serialize access.
pub fn next_session() -> io::Result<u64> {
    let h = Handle::open(true)?;
    let mut v = 0u64;
    let r = unsafe { s::nvs_get_u64(h.0, c"session".as_ptr(), &mut v) };
    if r != s::ESP_OK && r != s::ESP_ERR_NVS_NOT_FOUND { return Err(failure()); }
    v = v.checked_add(1).ok_or_else(failure)?;
    if unsafe { s::nvs_set_u64(h.0, c"session".as_ptr(), v) } != s::ESP_OK || unsafe { s::nvs_commit(h.0) } != s::ESP_OK { return Err(failure()); }
    Ok(v)
}
