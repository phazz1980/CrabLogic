mod config;
mod direct;
mod mqtt;
mod net_validate;
mod provision;
mod rng;
#[path = "core_flash.rs"]
mod core_flash;
mod layout;

pub use config::Config;
use core_flash::{CoreFlash, Layout};
use crab_update::{engine::{Engine, Grant, ReceiverPolicy}, preflight::{Inventory, OtaState, Rights, Slot}};
use esp_idf_svc::sys as s;
use p256::ecdsa::VerifyingKey;
use std::{io, sync::{Mutex, OnceLock, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

pub struct Runtime {
    pub config: Config,
    pub inventory: Inventory,
    pub key: VerifyingKey,
    pub engine: Mutex<Engine<CoreFlash>>,
    session_lock: Mutex<()>,
    maintenance: AtomicBool,
    started: Instant,
}
static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static LOCAL_HEALTH: AtomicBool = AtomicBool::new(false);
static GUARD_STARTED: AtomicBool = AtomicBool::new(false);
static BOOT_VERIFYING: AtomicBool = AtomicBool::new(false);

fn invalid() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "management configuration") }
fn hex(s: &str) -> io::Result<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() { return Err(invalid()); }
    s.as_bytes().chunks_exact(2).map(|p| {
        let x = std::str::from_utf8(p).map_err(|_| invalid())?;
        u8::from_str_radix(x, 16).map_err(|_| invalid())
    }).collect()
}
impl Runtime {
    pub fn policy(&self) -> ReceiverPolicy<'_> {
        ReceiverPolicy { inventory: &self.inventory, key_id: &self.config.key_id, key: &self.key }
    }
    pub fn grant(&self, session: u64, authorized: bool) -> Grant<'_> {
        Grant { board_id: &self.config.board_id, session, maintenance: self.maintenance(),
            rights: Rights { authenticated: authorized, core: authorized, components: false } }
    }
    pub fn session(&self) -> io::Result<u64> {
        let _lock = self.session_lock.lock().map_err(|_| invalid())?;
        config::next_session()
    }
    pub fn maintenance(&self) -> bool { self.maintenance.load(Ordering::Acquire) }
    pub fn now(&self) -> u64 { (unsafe { s::esp_timer_get_time() } as u64) / 1000 }
}
pub fn config() -> Option<&'static Config> { RUNTIME.get().map(|r| &r.config) }
pub fn local_command(line: &str) -> Option<bool> {
    if let Some(value) = line.strip_prefix("mgmt time ") { return Some(set_clock(value)); }
    provision::command(line)
}
fn set_clock(value: &str) -> bool {
    let Ok(seconds) = value.parse::<i64>() else { return false; };
    if !(1_735_689_600..=4_102_444_800).contains(&seconds) { return false; }
    let tv = s::timeval { tv_sec: seconds as s::time_t, tv_usec: 0 };
    unsafe { s::settimeofday(&tv, std::ptr::null()) == 0 }
}
pub fn reboot_local() -> bool {
    std::thread::Builder::new().name("crab-mgmt-reboot".into()).stack_size(4096).spawn(|| {
        std::thread::sleep(Duration::from_millis(750));
        unsafe { s::esp_restart() };
    }).is_ok()
}
pub fn boot_verifying() -> bool { BOOT_VERIFYING.load(Ordering::Acquire) }
pub fn pending_boot() -> bool {
    let p = unsafe { s::esp_ota_get_running_partition() };
    let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
    (!p.is_null() && unsafe { s::esp_ota_get_state_partition(p, &mut state) } == s::ESP_OK
        && state == s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY) || CoreFlash::candidate_running()
}
pub fn maintenance_usb() {
    if super::usb::init().is_err() { unsafe { s::esp_restart() }; }
    let mut buf = [0u8; 128];
    let mut line = Vec::with_capacity(32);
    loop {
        let n = super::usb::read(&mut buf, 20);
        for &b in &buf[..n] {
            if b == b'\n' {
                if let Some(value) = std::str::from_utf8(&line).ok().and_then(|l| l.strip_prefix("mgmt time ")) {
                    super::usb::write_raw(if set_clock(value) { b"ok\n" } else { b"err time\n" });
                } else if line == b"mgmt exit" {
                    super::usb::write_raw(b"ok\n");
                    std::thread::sleep(Duration::from_millis(500));
                    unsafe { s::esp_restart() };
                }
                line.clear();
            } else if b != b'\r' {
                if line.len() < 32 { line.push(b); } else { line.clear(); line.push(0); }
            }
        }
    }
}
pub fn request_maintenance() -> bool {
    if RUNTIME.get().is_none() || config::request_maintenance().is_err() { return false; }
    std::thread::Builder::new().name("crab-mgmt-reboot".into()).stack_size(4096).spawn(|| {
        std::thread::sleep(Duration::from_millis(750));
        unsafe { s::esp_restart() };
    }).is_ok()
}

fn create(config: Config) -> io::Result<Runtime> {
    let key = VerifyingKey::from_sec1_bytes(&hex(&config.key_hex)?).map_err(|_| invalid())?;
    if config.direct_port != 0 && hex(&config.direct_peer_sha256)?.len() != 32 { return Err(invalid()); }
    let flash = CoreFlash::new(layout::LAYOUT);
    flash.verify_inventory().map_err(|_| invalid())?;
    let (identity, sequence, security_epoch) = flash.running_identity().map_err(|_| invalid())?;
    let running = unsafe { s::esp_ota_get_running_partition() };
    if running.is_null() { return Err(invalid()); }
    let addr = unsafe { (*running).address };
    let mut ota_state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
    if unsafe { s::esp_ota_get_state_partition(running, &mut ota_state) } != s::ESP_OK { return Err(invalid()); }
    let inventory = Inventory {
        board_id: config.board_id.clone(), update_v1: true, chip: "esp32c3".into(), cpu: "rv32imc".into(),
        layout: layout::NAME.into(), profile_id: config.profile_id.clone(), runtime: "wamr".into(), flash_bytes: layout::CAPACITY,
        core_version: identity.version, core_build_id: identity.build_id, core_sha256: identity.sha256,
        core_abi: identity.abi, service_abi: identity.service_abi, security_epoch, sequence,
        core_slot_bytes: layout::SLOT_SIZE, core_rollback_available: true,
        component_staging_bytes: 0, rollback_reserve_bytes: 0, allowed_capabilities: vec![],
        transport: "management".into(), metadata_free_bytes: 0, metadata_required_bytes: 0,
        components: vec![], previous_core: None, previous_components: vec![],
        running_slot: if addr == 0x10000 { Slot::A } else { Slot::B },
        ota_state: if ota_state == s::esp_ota_img_states_t_ESP_OTA_IMG_VALID { OtaState::Valid }
            else if ota_state == s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY { OtaState::PendingVerify } else { OtaState::Unknown },
        transaction: None, transaction_active: false,
    };
    Ok(Runtime { config, inventory, key, engine: Mutex::new(Engine::new(flash, 4096, 30_000)),
        session_lock: Mutex::new(()), maintenance: AtomicBool::new(false), started: Instant::now() })
}

// Called after link_patches and before application startup. Invalid provisioning leaves the
// application and its USB recovery path untouched. A maintenance request is consumed once.
pub fn start() -> bool {
    // A pending boot must never wait indefinitely for configuration or application startup.
    if !GUARD_STARTED.swap(true, Ordering::AcqRel) { let _ = std::thread::Builder::new().name("crab-boot-guard".into()).stack_size(4096).spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        let p = unsafe { s::esp_ota_get_running_partition() };
        let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
        if !p.is_null() && unsafe { s::esp_ota_get_state_partition(p, &mut state) } == s::ESP_OK
            && state == s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
            unsafe { if s::esp_ota_check_rollback_is_possible() { s::esp_ota_mark_app_invalid_rollback_and_reboot(); } }
        }
    }); }
    let nvs_ready = unsafe { s::nvs_flash_init() } == s::ESP_OK;
    BOOT_VERIFYING.store(pending_boot(), Ordering::Release);
    if !nvs_ready { return false; }
    let p = unsafe { s::esp_ota_get_running_partition() };
    let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
    if p.is_null() || unsafe { s::esp_ota_get_state_partition(p, &mut state) } != s::ESP_OK
        || state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID { return false; }
    if CoreFlash::candidate_running() { return false; }
    if CoreFlash::clear_stale_candidate().is_err() { return false; }
    let Ok(cfg) = config::load() else { return false; };
    let Ok(rt) = create(cfg) else { return false; };
    let maintenance = config::take_maintenance() && rt.inventory.ota_state == OtaState::Valid && {
        let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
        let p = unsafe { s::esp_ota_get_running_partition() };
        unsafe { s::esp_ota_get_state_partition(p, &mut state) == s::ESP_OK && state == s::esp_ota_img_states_t_ESP_OTA_IMG_VALID }
    };
    rt.maintenance.store(maintenance, Ordering::Release);
    if RUNTIME.set(rt).is_err() { return false; }
    let rt = RUNTIME.get().unwrap();
    if rt.config.wifi_enabled { super::net::management_start(&rt.config); }
    if rt.config.eth_enabled {
        if let Err(error) = super::eth::management_start(&rt.config) {
            eprintln!("management Ethernet недоступен: {error}");
        }
    }
    if rt.config.direct_port != 0 {
        if let Err(error) = direct::spawn(rt) {
            eprintln!("management TLS недоступен: {error}");
        }
    }
    if rt.config.mqtt_enabled {
        if let Err(error) = mqtt::spawn(rt) {
            eprintln!("management MQTT недоступен: {error}");
        }
    }
    // One-shot window. Never reboot into an active update without allowing the backend
    // to retain the previous slot. The next boot starts the normal application.
    let watch = std::thread::Builder::new().name("crab-mgmt-watch".into()).stack_size(4096).spawn(move || {
        let mut pending_since = None;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let mut engine = rt.engine.lock().unwrap_or_else(|e| e.into_inner());
            if engine.state() == crab_update::engine::State::PendingHealth {
                // A committed image needs a controlled reboot for health confirmation.
                let since = *pending_since.get_or_insert(rt.now());
                if rt.maintenance() && rt.now().saturating_sub(since) >= 2000 { unsafe { s::esp_restart() }; }
            } else { pending_since = None; let _ = engine.tick(rt.now()); }
            if rt.maintenance() && rt.now() >= 300_000 {
                rt.maintenance.store(false, Ordering::Release);
                unsafe { s::esp_restart() };
            }
        }
    });
    if watch.is_err() { rt.maintenance.store(false, Ordering::Release); return false; }
    maintenance
}

// Called after USB init, storage open and local master initialization. Network availability
// is deliberately not a health requirement. A pending image without local health rolls back.
pub fn healthy(passed: bool) {
    LOCAL_HEALTH.store(passed, Ordering::Release);
    if RUNTIME.get().is_some() { return; }
    let p = unsafe { s::esp_ota_get_running_partition() };
    let mut state = s::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
    if p.is_null() || unsafe { s::esp_ota_get_state_partition(p, &mut state) } != s::ESP_OK
        || (state != s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY && !CoreFlash::candidate_running()) { return; }
    let Ok(cfg) = config::load() else { return; };
    let Ok(rt) = create(cfg) else { return; };
    let mut engine = rt.engine.lock().unwrap_or_else(|e| e.into_inner());
    let confirmed = engine.recover_pending(rt.now()).is_ok_and(|pending| pending)
        && engine.complete_health(rt.now()).is_ok();
    drop(engine);
    if confirmed {
        // Reboot before loading any user modules. The next boot builds a fresh inventory.
        let _ = config::take_maintenance();
        unsafe { s::esp_restart() };
    }
}
