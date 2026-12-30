//! USB-only signed time bootstrap for the managed C6 runtime. The ordinary
//! SNTP client is disabled while this owner is active. RTC proof is accepted
//! only across software resets; power loss requires a fresh USB exchange.
use super::{load_provision, nvs_open, Err, Provision};
use crab_update::{
    lease_receipt::VerifyingKey,
    trusted_time::{TimeVerifier, MIN_UNIX_SECONDS, STATEMENT_BYTES},
};
use esp_idf_svc::sys as s;
use sha2::{Digest, Sha256};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

static MANAGED: AtomicBool = AtomicBool::new(false);
static TRUSTED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
struct Challenges {
    seed: [u8; 32],
    counter: u64,
    pending: Option<([u8; 32], Instant)>,
}
static CHALLENGES: Mutex<Challenges> = Mutex::new(Challenges {
    seed: [0; 32],
    counter: 0,
    pending: None,
});
#[cfg(chip = "esp32c6")]
extern "C" {
    fn bootloader_random_enable();
    fn bootloader_random_disable();
}

#[optimize(size)]
pub(super) fn init() {
    MANAGED.store(true, Ordering::Release);
    // Called before initializing Wi-Fi, ADC or normal runtime peripherals.
    #[cfg(chip = "esp32c6")]
    unsafe {
        bootloader_random_enable();
        s::esp_fill_random(CHALLENGES.lock().unwrap().seed.as_mut_ptr().cast(), 32);
        bootloader_random_disable();
    }
    let software = unsafe { s::esp_reset_reason() == s::esp_reset_reason_t_ESP_RST_SW };
    if !software {
        return;
    }
    // The main task has a small stack. Verify the persisted signature on a
    // dedicated task before permitting any management TLS connection.
    let _ = std::thread::Builder::new()
        .stack_size(48 * 1024)
        .spawn(restore)
        .and_then(|task| {
            let _ = task.join();
            Ok(())
        });
}

#[optimize(size)]
fn restore() {
    let Ok(h) = nvs_open(false) else { return };
    let mut proof = [0; STATEMENT_BYTES];
    let mut n = proof.len();
    if unsafe {
        s::nvs_get_blob(
            h.0,
            c"time_proof".as_ptr(),
            proof.as_mut_ptr().cast(),
            &mut n,
        )
    } != s::ESP_OK
        || n != proof.len()
    {
        return;
    }
    if verify(&proof, proof[40..72].try_into().unwrap(), 0)
        .is_ok_and(|seconds| wall_seconds().is_some_and(|now| now >= seconds))
    {
        TRUSTED.store(true, Ordering::Release);
    }
}

pub(crate) fn managed() -> bool {
    MANAGED.load(Ordering::Acquire)
}

#[optimize(size)]
fn wall_seconds() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

#[optimize(size)]
pub(super) fn now_ms() -> Option<u64> {
    if !TRUSTED.load(Ordering::Acquire) {
        return None;
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    (MIN_UNIX_SECONDS * 1000..4_102_444_800_000)
        .contains(&ms)
        .then_some(ms)
}

#[optimize(size)]
fn pin(p: &Provision) -> Result<VerifyingKey, Err> {
    let h = nvs_open(false)?;
    let mut bytes = [0; 65];
    let mut n = bytes.len();
    super::ok(unsafe {
        s::nvs_get_blob(h.0, c"time_pub".as_ptr(), bytes.as_mut_ptr().cast(), &mut n)
    })?;
    if n != bytes.len() || bytes == p.authority || bytes == p.release || bytes == p.recovery {
        return Err(Err::Denied);
    }
    let key = VerifyingKey::from_sec1_bytes(&bytes).map_err(|_| Err::Denied)?;
    let device = crab_update::control::DeviceSigningKey::from_slice(&p.device_signing)
        .map_err(|_| Err::Denied)?;
    if device.verifying_key() == &key {
        return Err(Err::Denied);
    }
    Ok(key)
}

#[optimize(size)]
fn verify(proof: &[u8], challenge: [u8; 32], elapsed: u64) -> Result<u64, Err> {
    let p = load_provision()?;
    let key = pin(&p)?;
    let board = Sha256::digest(p.board_id().as_bytes()).into();
    let h = nvs_open(false)?;
    let mut floor = MIN_UNIX_SECONDS;
    let rc = unsafe { s::nvs_get_u64(h.0, c"time_floor".as_ptr(), &mut floor) };
    if rc != s::ESP_OK && rc != s::ESP_ERR_NVS_NOT_FOUND {
        return Err(Err::Io);
    }
    TimeVerifier::new(&key, board, floor)
        .verify(proof, challenge, elapsed)
        .map(|t| t.unix_seconds())
        .ok_or(Err::Denied)
}

#[optimize(size)]
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Called only by the physical USB reader. Every proof consumes its challenge,
/// including malformed or expired responses.
#[optimize(size)]
pub(crate) fn handle(line: &str) -> bool {
    if !managed() || (line != "ota-time-challenge" && !line.starts_with("ota-time-proof ")) {
        return false;
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        println!("err ota time busy");
        return true;
    }
    let line = line.to_owned();
    // P-256 verification and provision decoding must not run on crab-io's
    // small stack or on the scan thread.
    if std::thread::Builder::new()
        .stack_size(48 * 1024)
        .spawn(move || {
            handle_inner(&line);
            BUSY.store(false, Ordering::Release);
        })
        .is_err()
    {
        BUSY.store(false, Ordering::Release);
        println!("err ota time unavailable");
    }
    true
}

#[optimize(size)]
fn handle_inner(line: &str) -> bool {
    if !managed() {
        return false;
    }
    if line == "ota-time-challenge" {
        let result = (|| {
            let p = load_provision()?;
            pin(&p)?;
            let mut c = CHALLENGES.lock().map_err(|_| Err::State)?;
            if c.seed == [0; 32] {
                return Err(Err::State);
            }
            c.counter = c.counter.checked_add(1).ok_or(Err::State)?;
            let mut hash = Sha256::new();
            hash.update(c.seed);
            hash.update(c.counter.to_le_bytes());
            let challenge: [u8; 32] = hash.finalize().into();
            c.pending = Some((challenge, Instant::now()));
            Ok((
                hex(&Sha256::digest(p.board_id().as_bytes())),
                hex(&challenge),
            ))
        })();
        match result {
            Ok((board, challenge)) => println!("ota-time {board} {challenge}"),
            Err(_) => println!("err ota time unavailable"),
        }
        return true;
    }
    let Some(value) = line.strip_prefix("ota-time-proof ") else {
        return false;
    };
    let result = (|| {
        let (challenge, start) = CHALLENGES
            .lock()
            .map_err(|_| Err::State)?
            .pending
            .take()
            .ok_or(Err::State)?;
        if value.len() != STATEMENT_BYTES * 2 || !value.is_ascii() {
            return Err(Err::Denied);
        }
        let mut proof = [0; STATEMENT_BYTES];
        for (i, b) in proof.iter_mut().enumerate() {
            *b = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).map_err(|_| Err::Denied)?;
        }
        install(&proof, challenge, start.elapsed().as_millis() as u64)?;
        Ok(())
    })();
    if result.is_ok() {
        println!("ok")
    } else {
        println!("err ota time denied")
    }
    true
}

/// Shared verifier for a separately signed time statement. The physical USB
/// handler or the authenticated LAN wake worker owns the fresh challenge.
#[optimize(size)]
fn install(proof: &[u8], challenge: [u8;32], elapsed: u64) -> Result<(), Err> {
    let seconds = verify(proof, challenge, elapsed)?;
    let h = nvs_open(true)?;
    super::ok(unsafe { s::nvs_set_u64(h.0, c"time_floor".as_ptr(), seconds) })?;
    super::ok(unsafe {
        s::nvs_set_blob(
            h.0,
            c"time_proof".as_ptr(),
            proof.as_ptr().cast(),
            proof.len(),
        )
    })?;
    super::ok(unsafe { s::nvs_commit(h.0) })?;
    let tv = s::timeval {
        tv_sec: seconds as _,
        tv_usec: 0,
    };
    if unsafe { s::settimeofday(&tv, core::ptr::null()) } != 0 {
        return Err(Err::Io);
    }
    TRUSTED.store(true, Ordering::Release);
    Ok(())
}
/// Only called after verification of the enrolled authority's one-use LAN
/// wake proof. The independent time key, board hash, challenge, NVS floor
/// and round trip limit are still verified, even after a power cycle.
#[optimize(size)]
pub(super) fn install_lan(proof: &[u8], challenge: [u8;32], elapsed: u64) -> Result<(), Err> {
    if !managed() || BUSY.swap(true, Ordering::AcqRel) { return Err(Err::State); }
    let result = install(proof, challenge, elapsed);
    BUSY.store(false, Ordering::Release);
    result
}

/// A pending boot cannot start the normal scan or network. The dispatcher
/// has already initialized USB and returned after a failed continuation.
/// Only a valid signed time response can cause a retry.
#[optimize(size)]
pub(super) fn pending_usb() {
    let mut line = Vec::with_capacity(320);
    let mut discard = false;
    loop {
        if now_ms().is_some() {
            std::thread::sleep(std::time::Duration::from_millis(150));
            unsafe { s::esp_restart() };
        }
        let mut b = [0; 1];
        if crate::board::usb::read(&mut b, 100) == 0 {
            continue;
        }
        match b[0] {
            b'\n' => {
                if !discard {
                    if let Ok(s) = core::str::from_utf8(&line) {
                        handle(s.trim_end_matches('\r'));
                    }
                    if now_ms().is_some() {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        unsafe { s::esp_restart() };
                    }
                }
                line.clear();
                discard = false;
            }
            c if !discard && line.len() < 320 => line.push(c),
            _ => {
                line.clear();
                discard = true;
            }
        }
    }
}
