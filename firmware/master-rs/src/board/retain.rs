//! Values that survive a restart (`retain`, `retain_text`), in the NVS namespace `crab_mod` under
//! keys `k<key as 8 hex digits>`, the same as the C++ master: values it stored are read back.
//!
//! Reads (op 0) happen when a module starts and are synchronous. Writes (op 1) never touch the
//! flash in the step: the value goes into a bounded table of pending writes (`PENDING`) and the
//! thread `crab-nvs` does `nvs_set_*` and `nvs_commit`.
//!
//! - A newer value for a key that is still pending replaces the older one (coalescing), so a key
//!   that changes faster than the thread writes costs one write per round, not one per change.
//! - A read of a key that is pending returns the pending value, so a module restarted before the
//!   thread got to the write still reads what the old one saved. An entry leaves the table only
//!   after its commit (and only when nothing newer replaced it meanwhile).
//! - The table has `INTS` words and `TEXTS` texts. When it is full and the key is not in it, the
//!   write is not queued: it answers 0, the drop is counted and the thread reports the count to
//!   the journal. The module treats its value as saved all the same, so the flash keeps the older
//!   value until the variable changes again; at the write rate of the modules (a value is saved
//!   after it settled, at most once per period) a table of this size is not reached.
//! - The thread starts with the first successful open of the namespace (a module start). If it
//!   cannot start (no memory), writes fall back to the old synchronous way: data over speed.

use super::devices::uptime_ms;
use super::spin::Spin;
use crab_kernel::host::Mem;
use crab_master_rs::write_window::WriteWindow;
use esp_idf_svc::sys;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use crab_master_rs::retain_pending::{Job, Pending, MAX_TEXT};

/// Stack of `crab-nvs`: `nvs_set_blob` and `nvs_commit` run on it.
const STACK: usize = 4096;
/// The longest sleep of the thread between notifications, FreeRTOS ticks: a lost notification only
/// delays a write.
const WAIT_TICKS: u32 = 100;

/// Count of the flash writes: the thread records, `info` reads (the scan or `crab-io`). A "ceiling"
/// lock (`board/spin.rs`): the sections are a few instructions.
static WRITES: Spin<WriteWindow> = Spin::new(WriteWindow::new());
/// The namespace is open (`HANDLE` is valid). Opened by the scan when a module reads or writes
/// first; the thread only uses it.
static OPEN: AtomicBool = AtomicBool::new(false);
static HANDLE: AtomicU32 = AtomicU32::new(0);
/// The thread `crab-nvs` runs.
static STARTED: AtomicBool = AtomicBool::new(false);
/// The FreeRTOS task of the thread (for the wake-up).
static TASK: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());
/// Writes that found the table full since the thread last told the journal.
static DROPPED: AtomicU32 = AtomicU32::new(0);
/// Failed `nvs_set_*`/`nvs_commit` since the thread last told the journal, and the last code.
// Sticky unrecoverable admission/synchronous-write error. A later empty
// queue cannot prove preservation of a value we never accepted.
static LOST: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicU32 = AtomicU32::new(0);
static LAST_ERR: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(0);

/// Counts a failed NVS call; asynchronous entries remain pending until confirmed.
fn note_err(err: sys::esp_err_t) {
    if err != sys::ESP_OK {
        LAST_ERR.store(err, Ordering::Relaxed);
        FAILED.fetch_add(1, Ordering::Relaxed);
    }
}

static PENDING: Spin<Pending> = Spin::new(Pending::new());

/// The open namespace; opened at the first use (the flash partition may already be up for Wi-Fi).
/// Only the scan opens it (a module start), so there is no race; the thread starts after it.
fn handle() -> Option<sys::nvs_handle_t> {
    if OPEN.load(Ordering::Acquire) {
        return Some(HANDLE.load(Ordering::Relaxed));
    }
    let mut h: sys::nvs_handle_t = 0;
    // SAFETY: plain calls; a second init of a ready partition is harmless.
    let opened = unsafe {
        if sys::nvs_flash_init() != sys::ESP_OK {
            return None;
        }
        sys::nvs_open(
            c"crab_mod".as_ptr(),
            sys::nvs_open_mode_t_NVS_READWRITE,
            &mut h,
        ) == 0
    };
    if !opened {
        return None;
    }
    HANDLE.store(h, Ordering::Relaxed);
    OPEN.store(true, Ordering::Release);
    if !STARTED.load(Ordering::Acquire) && super::spawn_background(b"crab-nvs\0", STACK, run) {
        STARTED.store(true, Ordering::Release);
    }
    Some(h)
}

fn count_write() {
    WRITES.lock_ceiling().record(uptime_ms());
}

/// True when no value waits for the writing thread (before a restart of the board).
pub fn is_flushed() -> bool {
    let p = PENDING.lock_ceiling();
    !LOST.load(Ordering::Acquire) && p.drained()
}

/// Must be called only after pausing producers. Queue entries are removed
/// only after a successful commit and readback. A timeout/lost value refuses
/// the handoff; it is not an implicit success.
pub(super) fn drain(timeout: std::time::Duration) -> bool {
    if LOST.load(Ordering::Acquire) {
        return false;
    }
    let started = std::time::Instant::now();
    wake();
    while !is_flushed() && started.elapsed() < timeout {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    is_flushed()
}

/// `(writes since boot, writes in the last hour)` of actual NVS writes.
pub fn write_counts() -> (u32, u32) {
    let mut w = WRITES.lock_ceiling();
    let hour = w.last_hour(uptime_ms());
    (w.total(), hour)
}

/// `(used, free)` NVS entries of the default partition, when the statistics are available.
pub fn nvs_entries() -> Option<(usize, usize)> {
    // SAFETY: a null partition name means the default one; the out-parameter lives through the call.
    unsafe {
        let mut st: sys::nvs_stats_t = core::mem::zeroed();
        if sys::nvs_get_stats(core::ptr::null(), &mut st) == 0 {
            Some((st.used_entries as usize, st.free_entries as usize))
        } else {
            None
        }
    }
}

/// The NVS key `k<8 hex digits>` as a C string, on the stack.
fn key(key: i32) -> [u8; 10] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut name = *b"k00000000\0";
    let v = key as u32;
    for (i, c) in name[1..9].iter_mut().enumerate() {
        *c = HEX[(v >> (28 - 4 * i) & 0xF) as usize];
    }
    name
}

/// Wakes the thread: something is pending.
fn wake() {
    let task = TASK.load(Ordering::Acquire);
    if !task.is_null() {
        // SAFETY: the task of the thread never ends once started.
        unsafe {
            sys::xTaskGenericNotify(
                task.cast(),
                0,
                1,
                sys::eNotifyAction_eSetBits,
                core::ptr::null_mut(),
            )
        };
    }
}

/// Writes a word when it differs from the stored one.
fn flush_int(h: sys::nvs_handle_t, k: i32, value: u32) -> bool {
    let name = key(k);
    let mut stored = 0u32;
    let found = unsafe { sys::nvs_get_u32(h, name.as_ptr().cast(), &mut stored) } == sys::ESP_OK;
    if !found || stored != value {
        let set = unsafe { sys::nvs_set_u32(h, name.as_ptr().cast(), value) };
        count_write();
        note_err(set);
        if set != sys::ESP_OK {
            return false;
        }
    }
    // Always commit: an earlier failed commit may leave the value visible
    // through the handle, but not confirmed durable.
    let committed = unsafe { sys::nvs_commit(h) };
    note_err(committed);
    if committed != sys::ESP_OK {
        return false;
    }
    let read = unsafe { sys::nvs_get_u32(h, name.as_ptr().cast(), &mut stored) };
    note_err(read);
    if read == sys::ESP_OK && stored != value {
        note_err(sys::ESP_FAIL);
    }
    read == sys::ESP_OK && stored == value
}

/// Writes a text, confirming commit and readback before admission is complete.
fn flush_text(h: sys::nvs_handle_t, k: i32, now: &[u8]) -> bool {
    let name = key(k);
    let mut stored = [0u8; MAX_TEXT + 1];
    let mut len = stored.len();
    let found = unsafe {
        sys::nvs_get_blob(
            h,
            name.as_ptr().cast(),
            stored.as_mut_ptr().cast(),
            &mut len,
        )
    } == sys::ESP_OK;
    if !found || stored.get(..len) != Some(now) {
        let set =
            unsafe { sys::nvs_set_blob(h, name.as_ptr().cast(), now.as_ptr().cast(), now.len()) };
        count_write();
        note_err(set);
        if set != sys::ESP_OK {
            return false;
        }
    }
    let committed = unsafe { sys::nvs_commit(h) };
    note_err(committed);
    if committed != sys::ESP_OK {
        return false;
    }
    len = stored.len();
    let read = unsafe {
        sys::nvs_get_blob(
            h,
            name.as_ptr().cast(),
            stored.as_mut_ptr().cast(),
            &mut len,
        )
    };
    note_err(read);
    if read == sys::ESP_OK && stored.get(..len) != Some(now) {
        note_err(sys::ESP_FAIL);
    }
    read == sys::ESP_OK && stored.get(..len) == Some(now)
}

/// The thread `crab-nvs`: writes the pending values one by one, then sleeps until the scan
/// queues one.
fn run() {
    // SAFETY: the handle of the calling task.
    TASK.store(
        unsafe { sys::xTaskGetCurrentTaskHandle() }.cast(),
        Ordering::Release,
    );
    let mut last_report = std::time::Instant::now();
    loop {
        if last_report.elapsed() >= std::time::Duration::from_secs(1) {
            last_report = std::time::Instant::now();
            let dropped = DROPPED.swap(0, Ordering::Relaxed);
            if dropped > 0 {
                super::notes::push(
                    "retain",
                    format!("запись retain пропущена, очередь заполнена: {dropped}"),
                );
            }
            let failed = FAILED.swap(0, Ordering::Relaxed);
            if failed > 0 {
                super::notes::push(
                    "retain",
                    format!(
                        "запись во флеш не удалась: {failed}, код {} (NVS заполнен?)",
                        LAST_ERR.load(Ordering::Relaxed)
                    ),
                );
            }
        }
        let job = PENDING.lock_ceiling().next_job();
        // Opened before the thread starts; only a lost handle would end here.
        let Some(h) = handle() else {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        };
        match job {
            Some(job @ Job::Int { key, value, .. }) => {
                let confirmed = flush_int(h, key, value);
                PENDING.lock_ceiling().finish(job, confirmed);
                if !confirmed {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
            Some(Job::Text(e)) => {
                let confirmed = flush_text(h, e.key, &e.data[..usize::from(e.len)]);
                PENDING.lock_ceiling().finish(Job::Text(e), confirmed);
                if !confirmed {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
            None => {
                // A put after `next_job` found nothing sets the bit, so this returns at once.
                // SAFETY: waits on the notification of the calling task.
                unsafe { sys::ulTaskGenericNotifyTake(0, 1, WAIT_TICKS) };
            }
        }
    }
}

/// `retain(op, key, value)`: op 0 reads (`value` is the default), op 1 writes a changed value.
pub fn retain(op: i32, k: i32, value: i32) -> i32 {
    if op == 0 {
        // A value that is still waiting for the thread is the newest one.
        if let Some(v) = PENDING.lock_scan().int(k) {
            return v as i32;
        }
        let Some(h) = handle() else {
            return value;
        };
        let name = key(k);
        let mut stored = 0u32;
        // SAFETY: a valid handle and key; the out-parameter lives through the call.
        let found = unsafe { sys::nvs_get_u32(h, name.as_ptr().cast(), &mut stored) } == 0;
        return if found { stored as i32 } else { value };
    }
    let Some(h) = handle() else {
        LOST.store(true, Ordering::Release);
        return 0;
    };
    if !STARTED.load(Ordering::Acquire) {
        // No thread (no memory for it): the write happens here, as it used to.
        let ok = flush_int(h, k, value as u32);
        if !ok {
            LOST.store(true, Ordering::Release);
        }
        return i32::from(ok);
    }
    if PENDING.lock_scan().put_int(k, value as u32) {
        wake();
        1
    } else {
        LOST.store(true, Ordering::Release);
        DROPPED.fetch_add(1, Ordering::Relaxed);
        0
    }
}

/// `retain_text(op, key, ptr, n)`: op 0 reads into the memory and returns the length, or -1 when
/// nothing is stored; op 1 writes a changed text (up to 128 bytes).
pub fn retain_text(op: i32, k: i32, ptr: i32, n: i32, mem: &mut Mem<'_>) -> i32 {
    let Some(h) = handle() else {
        if op != 0 {
            LOST.store(true, Ordering::Release);
        }
        return -1;
    };
    if n < 0 {
        return -1;
    }
    if op == 0 {
        let mut stored = [0u8; MAX_TEXT + 1];
        // A text that is still waiting for the thread is the newest one.
        let pending = {
            let q = PENDING.lock_scan();
            q.text(k).map(|e| {
                let len = usize::from(e.len);
                stored[..len].copy_from_slice(&e.data[..len]);
                len
            })
        };
        let len = match pending {
            Some(len) => len,
            None => {
                let name = key(k);
                let mut len = stored.len();
                // SAFETY: the buffer and its length live through the call.
                let found = unsafe {
                    sys::nvs_get_blob(
                        h,
                        name.as_ptr().cast(),
                        stored.as_mut_ptr().cast(),
                        &mut len,
                    )
                } == 0
                    && len >= 1;
                if !found {
                    return -1;
                }
                len
            }
        };
        let take = (len - 1).min(n as usize);
        return if mem.write(ptr, &stored[..take]) {
            take as i32
        } else {
            -1
        };
    }
    let Some(text) = mem.slice(ptr, (n as usize).min(MAX_TEXT)) else {
        return -1;
    };
    if !STARTED.load(Ordering::Acquire) {
        // No thread (no memory for it): the write happens here, as it used to.
        let mut now = [0u8; MAX_TEXT + 1];
        now[..text.len()].copy_from_slice(text);
        now[text.len()] = 1;
        let ok = flush_text(h, k, &now[..text.len() + 1]);
        if !ok {
            LOST.store(true, Ordering::Release);
        }
        return i32::from(ok);
    }
    if PENDING.lock_scan().put_text(k, text) {
        wake();
        1
    } else {
        LOST.store(true, Ordering::Release);
        DROPPED.fetch_add(1, Ordering::Relaxed);
        0
    }
}
