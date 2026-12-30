//! What the debugger reads, published by the scan after every step (`specs/fast-cycle`): the
//! thread `crab-io` answers `list`, `info`, `out`, `ev` and `log` from here, so a poll of the
//! editor never takes time from the scan. The scan only `try_lock`s: it never waits for the
//! debugger, a busy snapshot is published one step later.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};

use crab_kernel::host::OutputEvent;
use crab_master_rs::boot_guard;
use crab_master_rs::cycle::Cycle;
use crab_master_rs::journal_lease::active;
use crab_master_rs::protocol::{
    format_debug_text, format_events, format_outputs, format_rates, format_scope_line,
};
use crab_master_rs::watch::{Watch, LEASE_MS};
use esp_idf_svc::sys;

use super::spin::{Guard, Spin};
use super::{aot_caps_suffix, devices, free_heap, retain, MODCAPS};

/// Lines the journal keeps.
pub const JOURNAL_LINES: usize = 16;
/// Output events kept per module until an `ev` takes them.
pub const EVENTS: usize = 64;
const SCOPE_LIMIT: usize = 256;
static LAST_SCOPE: AtomicU32 = AtomicU32::new(0);
static LOST: AtomicU32 = AtomicU32::new(0);

pub fn expire_scope() {
    let last = LAST_SCOPE.load(Ordering::Relaxed);
    if last != 0 && (devices::millis() as u32).wrapping_sub(last) >= LEASE_MS {
        let mut s = snap();
        if LAST_SCOPE
            .compare_exchange(last, 0, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            s.capture = VecDeque::new();
            for m in &mut s.modules {
                m.scope_at = None;
                m.initial = 0;
                m.numbers = 0;
                m.bits = None;
            }
        }
    }
}

pub struct Change {
    module: u16,
    slot: u8,
    word: u32,
    ms: u32,
}

fn configure(name: &str, update: impl FnOnce(&mut ModuleView)) {
    let result = {
        let mut s = snap();
        let Snapshot {
            modules, capture, ..
        } = &mut *s;
        if let Some((idx, m)) = modules.iter_mut().enumerate().find(|(_, m)| m.name == name) {
            update(m);
            capture.retain(|e| e.module as usize != idx || m.numbers & (1 << e.slot) != 0);
            if m.numbers != 0 && capture.capacity() < SCOPE_LIMIT {
                capture.reserve_exact(SCOPE_LIMIT - capture.len());
            }
            let now = devices::millis() as u32;
            m.scope_at = Some(now);
            m.watch.renew(now);
            LAST_SCOPE.store(m.scope_at.unwrap().max(1), Ordering::Relaxed);
            "ok"
        } else {
            "err no such module"
        }
    };
    println!("{result}");
}

pub fn watch_select(name: &str, crc: u32, numbers: u128, texts: u32) {
    let result = {
        let mut s = snap();
        let Snapshot {
            modules, capture, ..
        } = &mut *s;
        if let Some((index, m)) = modules
            .iter_mut()
            .enumerate()
            .find(|(_, m)| m.name == name && m.live)
        {
            if m.crc != crc {
                "err watch image mismatch"
            } else if !m.mask_supported {
                "err watch mask not supported"
            } else {
                if m.selection != (numbers, texts) {
                    m.selection = (numbers, texts);
                    m.watch.ready = false;
                    m.initial |= m.numbers & numbers;
                    m.events.clear();
                    capture.retain(|e| e.module as usize != index);
                }
                if numbers != 0 || texts != 0 {
                    m.watch.renew(devices::millis() as u32);
                }
                "ok"
            }
        } else {
            "err watch no such module"
        }
    };
    println!("{result}");
}

pub fn scope_mask(name: &str, numbers: u128, bits: u128) {
    configure(name, |m| {
        m.initial |= numbers & !m.numbers;
        m.numbers = numbers;
        m.bits = Some(bits);
        m.events
            .retain(|e| e.slot < 128 && bits & (1 << e.slot) != 0);
    });
}

pub fn scope_add(name: &str, slot: usize) {
    if slot >= 128 {
        return println!("err slot");
    }
    configure(name, |m| {
        m.numbers |= 1 << slot;
        m.initial |= 1 << slot;
    });
}

pub fn scope_del(name: &str, slot: usize) {
    if slot >= 128 {
        return println!("err slot");
    }
    configure(name, |m| m.numbers &= !(1 << slot));
}

pub fn scope_clear() {
    {
        let mut s = snap();
        s.capture = VecDeque::new();
        LAST_SCOPE.store(0, Ordering::Relaxed);
        LOST.store(0, Ordering::Relaxed);
        for m in &mut s.modules {
            m.numbers = 0;
            m.initial = 0;
            m.bits = None;
            m.scope_at = None;
            m.events_at = None;
            m.events.clear();
            m.lost = 0;
        }
    }
    println!("ok");
}

// Copy the bounded queue under the lock; format and transmit on the I/O thread.
pub fn answer_scope_read() {
    let now = devices::millis() as u32;
    let (changes, names) = {
        let mut s = snap();
        LAST_SCOPE.store(now.max(1), Ordering::Relaxed);
        if s.capture.capacity() < SCOPE_LIMIT && s.modules.iter().any(|m| m.numbers != 0) {
            s.capture.reserve_exact(SCOPE_LIMIT);
        }
        let names: Vec<_> = s
            .modules
            .iter_mut()
            .map(|m| {
                if m.numbers != 0 {
                    m.watch.renew(now);
                    m.scope_at = Some(now);
                }
                m.name.clone()
            })
            .collect();
        (s.capture.drain(..).collect::<Vec<_>>(), names)
    };
    let lost = LOST.swap(0, Ordering::Relaxed);
    for (i, chunk) in changes.chunks(64).enumerate() {
        let samples = chunk.iter().filter_map(|e| {
            names
                .get(e.module as usize)
                .map(|name| (name.as_str(), e.slot, e.word, e.ms))
        });
        println!(
            "{}",
            format_scope_line(now, if i == 0 { lost } else { 0 }, samples)
        );
    }
    if changes.is_empty() && lost != 0 {
        println!("{}", format_scope_line(now, lost, core::iter::empty()));
    }
    println!("ok");
}

/// The figures of a module that change every step.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub run: bool,
    pub steps: u32,
    pub restarts: u32,
    pub last_us: u32,
    pub max_us: u32,
    pub period_max_us: u32,
    pub sum_us: u32,
    pub qlost: u32,
    pub mem: u32,
    pub heap: u32,
}

/// A module as the debugger sees it.
pub struct ModuleView {
    pub watch: Watch,
    pub selection: (u128, u32),
    pub mask_supported: bool,
    numbers: u128,
    initial: u128,
    bits: Option<u128>,
    scope_at: Option<u32>,
    events_at: Option<u32>,
    pub name: String,
    /// It has an instance (`out`, `ev` answer for it).
    pub live: bool,
    pub len: usize,
    pub crc: u32,
    pub mode: &'static str,
    pub stats: Stats,
    /// The output words, copied every step.
    pub outputs: Vec<u32>,
    pub rises: Vec<u32>,
    pub sample_ms: u32,
    pub debug_text: Vec<Option<Vec<u8>>>,
    pub events: VecDeque<OutputEvent>,
    pub lost: u32,
}

impl ModuleView {
    // A layout rebuild (including a restart of the same image) invalidates
    // samples, not subscriptions. Never reuse slot numbers across a CRC change.
    pub fn inherit(&mut self, previous: &Self) {
        if self.crc == previous.crc && self.live && previous.live {
            self.numbers = previous.numbers;
            self.initial = self.numbers;
            self.bits = previous.bits;
            self.events_at = previous.events_at;
            self.scope_at = previous.scope_at;
            self.watch = previous.watch;
            self.selection = previous.selection;
            self.watch.ready = false;
        }
    }

    pub fn sleep(&mut self, index: usize, capture: &mut VecDeque<Change>) {
        capture.retain(|e| e.module as usize != index);
        self.initial = self.numbers;
        self.outputs.clear();
        self.events.clear();
        self.events_at = None;
        self.lost = 0;
    }

    pub fn event_mask(&mut self, now: u32) -> u128 {
        if self
            .events_at
            .is_some_and(|t| now.wrapping_sub(t) < LEASE_MS)
        {
            self.bits.unwrap_or(u128::MAX) & self.selection.0
        } else {
            self.events_at = None;
            0
        }
    }

    pub fn capturing(&mut self, now: u32) -> bool {
        if self
            .scope_at
            .is_some_and(|t| now.wrapping_sub(t) >= LEASE_MS)
        {
            self.scope_at = None;
            self.initial = self.numbers;
        }
        self.scope_at.is_some() && self.numbers != 0
    }

    pub fn capture_changes(
        &mut self,
        index: usize,
        ms: u32,
        words: &[crab_kernel::host::Word],
        queue: &mut VecDeque<Change>,
    ) {
        let mut mask = self.numbers & self.selection.0;
        while mask != 0 {
            let slot = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let Some(&crab_kernel::host::Word(word)) = words.get(slot) else {
                continue;
            };
            if self.initial & (1 << slot) == 0 && self.outputs.get(slot) == Some(&word) {
                continue;
            }
            self.initial &= !(1 << slot);
            if queue.len() == SCOPE_LIMIT {
                queue.pop_front();
                LOST.fetch_add(1, Ordering::Relaxed);
            }
            queue.push_back(Change {
                module: index as u16,
                slot: slot as u8,
                word,
                ms,
            });
        }
    }

    pub fn new(name: String, live: bool, len: usize, crc: u32, mode: &'static str) -> Self {
        Self {
            name,
            watch: Watch::default(),
            selection: (u128::MAX, u32::MAX),
            mask_supported: false,
            numbers: 0,
            initial: 0,
            bits: None,
            scope_at: None,
            events_at: None,
            live,
            len,
            crc,
            mode,
            stats: Stats::default(),
            outputs: Vec::new(),
            rises: Vec::new(),
            sample_ms: 0,
            debug_text: Vec::new(),
            events: VecDeque::with_capacity(EVENTS),
            lost: 0,
        }
    }
}

/// A stored area as `info` prints it.
pub struct AreaView {
    pub name: String,
    pub at: usize,
    pub len: usize,
    pub gen: u32,
    pub mode: &'static str,
    pub memory: u32,
    pub allow: String,
}

pub struct Snapshot {
    pub capture: VecDeque<Change>,
    /// The layout of the master this snapshot was built for (modules started or removed).
    pub layout: u32,
    pub modules: Vec<ModuleView>,
    pub areas: Vec<AreaView>,
    /// Free, capacity and largest free block of the `crabmod` storage.
    pub storage: (usize, usize, usize),
    pub bad_boots: u32,
    pub cycle: Option<Cycle>,
}

pub static SNAP: Spin<Snapshot> = Spin::new(Snapshot {
    capture: VecDeque::new(),
    layout: u32::MAX,
    modules: Vec::new(),
    areas: Vec::new(),
    storage: (0, 0, 0),
    bad_boots: 0,
    cycle: None,
});

/// Module errors and `log` lines of modules: (milliseconds since start, text). A "ceiling" lock:
/// the scan writes, `crab-io` copies the lines out above the scan priority.
static JOURNAL: Spin<VecDeque<(u32, String)>> = Spin::new(VecDeque::new());

/// The scan only tries this lock (a step later when busy); `crab-io` waits for it.
fn snap() -> Guard<'static, Snapshot> {
    SNAP.lock_wait()
}

static TRACE_REFRESH: AtomicU32 = AtomicU32::new(0);
static TRACE: Spin<VecDeque<(u32, String)>> = Spin::new(VecDeque::new());
static TRACE_LOST: AtomicU32 = AtomicU32::new(0);

fn trace_now() -> u32 {
    devices::uptime_ms() as u32 | 1
}

pub fn trace_active() -> bool {
    let last = TRACE_REFRESH.load(Ordering::Acquire);
    if last == 0 {
        return false;
    }
    if active(trace_now(), last) {
        return true;
    }
    let _ = TRACE_REFRESH.compare_exchange(last, 0, Ordering::AcqRel, Ordering::Relaxed);
    false
}

pub fn trace(ms: u32, text: &str) {
    if !trace_active() {
        return;
    }
    let Some(mut queue) = TRACE.try_lock() else {
        TRACE_LOST.fetch_add(1, Ordering::Relaxed);
        return;
    };
    if !trace_active() {
        return;
    }
    if queue.len() == JOURNAL_LINES {
        queue.pop_front();
        TRACE_LOST.fetch_add(1, Ordering::Relaxed);
    }
    // A text record cannot inject a line into the debug protocol or grow without bound.
    let end = text.char_indices().nth(256).map_or(text.len(), |(i, _)| i);
    queue.push_back((ms, text[..end].replace(['\r', '\n'], " ")));
}

pub fn answer_trace(on: bool) {
    // Use a non-waiting lock: this command may also be executed by the scan.
    let Some(mut queue) = TRACE.try_lock() else {
        if !on {
            TRACE_REFRESH.store(0, Ordering::Release);
        }
        return;
    };
    if !on || !trace_active() {
        *queue = VecDeque::new();
        TRACE_LOST.store(0, Ordering::Relaxed);
    }
    if !on {
        TRACE_REFRESH.store(0, Ordering::Release);
        return;
    }
    TRACE_REFRESH.store(trace_now(), Ordering::Release);
    let entries = std::mem::take(&mut *queue);
    let lost = TRACE_LOST.swap(0, Ordering::Relaxed);
    drop(queue);
    for (ms, text) in entries {
        println!("journal> {ms} {text}");
    }
    if lost > 0 {
        println!("journal> {} [journal] lost={lost}", trace_now());
    }
}

pub fn log(ms: u32, line: String) {
    trace(ms, &line);
    let mut j = JOURNAL.lock_scan();
    if j.len() == JOURNAL_LINES {
        j.pop_front();
    }
    j.push_back((ms, line));
}

/// `log`.
pub fn answer_log() {
    let lines: Vec<(u32, String)> = JOURNAL.lock_ceiling().iter().cloned().collect();
    for (ms, text) in lines {
        println!("{ms} {text}");
    }
    println!("end");
}

/// `list`: the figures are copied under the lock and printed after it.
pub fn answer_list() {
    let (modules, bad_boots, cycle) = {
        let s = snap();
        let modules: Vec<(String, Stats, u32, usize, &'static str, u32)> = s
            .modules
            .iter()
            .map(|m| {
                let out0 = m.outputs.first().copied().unwrap_or(0);
                (m.name.clone(), m.stats, out0, m.len, m.mode, m.crc)
            })
            .collect();
        (modules, s.bad_boots, s.cycle.clone())
    };
    for (name, st, out0, len, mode, crc) in modules {
        println!(
            "{} {} steps={} restarts={} out0={:08x} us={}/{}/{}/{} qlost={} mem={} code={} wasm={} mode={} crc={:08x}",
            name,
            if st.run { "run" } else { "stop" },
            st.steps,
            st.restarts,
            out0,
            st.last_us,
            st.max_us,
            st.period_max_us,
            st.sum_us,
            st.qlost,
            st.mem,
            st.heap.saturating_sub(st.mem),
            len,
            mode,
            crc
        );
    }
    // What this master has of the features of the C++ one: step times, modules in flash,
    // output events (`ev`); `aot` is its own: it takes XIP AOT images, built for the CPU named
    // next to it (the editor does not compile for a CPU it does not see here).
    #[cfg(chip = "esp32")]
    println!("caps=us,bus,text,scope_stream,scope_mask,watch_mask,rate,baud460800");
    #[cfg(not(chip = "esp32"))]
    println!("caps=us,bus,text,scope_stream,scope_mask,watch_mask,rate");
    #[cfg(feature = "transient4-control")]
    let managed = if super::ota_boot::trusted_clock::managed() {
        if cfg!(feature="mqtt-ota"){",transient4_managed,mqtt_ota1"}else{",transient4_managed"}
    } else {
        ""
    };
    #[cfg(not(feature = "transient4-control"))]
    let managed = "";
    println!("modcaps={MODCAPS}{}{managed}", aot_caps_suffix());
    // The Rust master is not built per project: the editor reads this prefix as "current".
    println!("id=rs-{}", env!("CARGO_PKG_VERSION"));
    // The address of the Wi-Fi client, once it has one: the editor shows it on the Wi-Fi block.
    let ip = super::net::wifi_ip().to_le_bytes();
    if ip != [0; 4] {
        println!("ip={}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]);
    }
    // Safe mode after a boot loop: the editor warns that the stored modules do not run.
    if boot_guard::safe(bad_boots) {
        println!("safe={bad_boots}");
    }
    // SAFETY: plain queries of the heap.
    let (largest, min) = unsafe {
        (
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
            sys::esp_get_minimum_free_heap_size(),
        )
    };
    // Board clock, independent of project load and of the 32-bit module clock.
    println!(
        "free={} largest={largest} min={min} uptime_ms={}",
        free_heap(),
        devices::uptime_ms(),
    );
    for (name, caps) in [
        ("internal", sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT),
        ("default", sys::MALLOC_CAP_DEFAULT),
        ("psram", sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT),
    ] {
        unsafe {
            if sys::heap_caps_get_total_size(caps) != 0 {
                println!(
                    "heap={name} free={} largest={} min={}",
                    sys::heap_caps_get_free_size(caps),
                    sys::heap_caps_get_largest_free_block(caps),
                    sys::heap_caps_get_minimum_free_size(caps)
                );
            }
        }
    }
    // Stack never used by this thread (`crab-io`) since its start, bytes.
    // SAFETY: a null handle means the calling task.
    let left = unsafe { sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) };
    // The thread `crab-i2c` (queued I²C writes) is there once a module sent.
    match super::i2c_send::stack_left() {
        Some(i2c) => println!("stack=crab-io:{left},crab-i2c:{i2c}"),
        None => println!("stack=crab-io:{left}"),
    }
    if let Some(c) = cycle {
        println!(
            "cycle period={} steps={} gap={} over={} late50={} late100={} between={}",
            c.period_us(),
            c.steps,
            c.gap_max_us,
            c.overruns,
            c.late50,
            c.late100,
            c.between_max_us
        );
    }
    println!("end");
}

/// `info`.
pub fn answer_info() {
    let (storage, areas) = {
        let s = snap();
        let areas: Vec<String> = s
            .areas
            .iter()
            .map(|a| {
                let allow = if a.allow.is_empty() { "-" } else { &a.allow };
                format!(
                    "{} at={} len={} gen={} mode={} mem={} allow={allow}",
                    a.name, a.at, a.len, a.gen, a.mode, a.memory
                )
            })
            .collect();
        (s.storage, areas)
    };
    println!("master=crab-master-rs {}", env!("CARGO_PKG_VERSION"));
    // Why the board last started (a crash shows as `panic` or a watchdog), and the bad starts in a
    // row: for bug reports (`specs/bug-report`).
    let reason = super::reboot::reason();
    let bad = snap().bad_boots;
    // `trip=scan:<ms>`: the scan watchdog restarted the board (the step ran past that limit).
    match super::watchdog::boot_trip() {
        Some(ms) => println!("reset={reason} bad={bad} trip=scan:{ms}"),
        None => println!("reset={reason} bad={bad}"),
    }
    println!("crabmod={}/{} largest={}", storage.0, storage.1, storage.2);
    for line in areas {
        println!("{line}");
    }
    let (total, hour) = retain::write_counts();
    match retain::nvs_entries() {
        Some((used, free)) => println!("nvs writes={total} hour={hour} used={used} free={free}"),
        None => println!("nvs writes={total} hour={hour}"),
    }
    println!("{}", super::netcmd::status_line());
    println!("end");
}

// Called only by the I/O task. Drop SNAP before waiting, so the scan can
// publish the first complete sample. Reject a swap or a stalled/paused scan.
pub fn wake(name: &str) -> bool {
    let mut layout = None;
    for _ in 0..32 {
        {
            let mut s = snap();
            if layout.is_some_and(|l| l != s.layout) {
                return false;
            }
            layout = Some(s.layout);
            let Some(m) = s.modules.iter_mut().find(|m| m.name == name && m.live) else {
                return true; // use the command's normal unknown-module response
            };
            m.watch.renew(devices::millis() as u32);
            if m.watch.ready {
                return true;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    false
}

/// `out <name> <count>`.
pub fn answer_outputs(name: &str, count: usize) {
    let report = {
        let mut s = snap();
        s.modules
            .iter_mut()
            .find(|m| m.name == name && m.live && m.watch.ready)
            .map(|m| {
                // Renew capture from normal polling even when the oscilloscope is closed.
                if m.bits.is_some() || m.numbers != 0 {
                    let now = devices::millis() as u32;
                    m.scope_at = Some(now);
                    LAST_SCOPE.store(now.max(1), Ordering::Relaxed);
                }
                (
                    m.outputs.clone(),
                    m.rises.clone(),
                    m.bits.unwrap_or(0) & m.selection.0,
                    m.sample_ms,
                    m.stats.steps,
                    m.selection.0,
                )
            })
    };
    match report {
        Some((words, rises, mask, ms, steps, selected)) => {
            if mask != 0 {
                println!("{}", format_rates(name, ms, steps, mask, &rises));
            }
            if selected == u128::MAX {
                println!("{}", format_outputs(&words, count));
            } else {
                use std::fmt::Write as _;
                let mut line = String::from("out");
                for slot in 0..count.min(128) {
                    if selected & (1u128 << slot) != 0 {
                        let _ = write!(
                            line,
                            " {:08x}",
                            words.get(slot).copied().unwrap_or_default()
                        );
                    } else {
                        line.push_str(" -");
                    }
                }
                println!("{line}");
            }
            println!("ok");
        }
        None => println!("err no such module"),
    }
}

/// `text <name> <slot>`: only a previously published debug sample, not raw module memory.
pub fn answer_debug_text(name: &str, slot: usize) {
    let sample = {
        let s = snap();
        s.modules
            .iter()
            .find(|m| {
                m.name == name
                    && m.live
                    && m.watch.ready
                    && slot < 32
                    && m.selection.1 & (1u32 << slot) != 0
            })
            .and_then(|m| m.debug_text.get(slot))
            .cloned()
            .flatten()
    };
    println!("{}", format_debug_text(name, slot, sample.as_deref()));
    println!("ok");
}

/// `ev <name>`: takes the events published so far.
pub fn answer_events(name: &str) {
    let taken = {
        let mut s = snap();
        s.modules
            .iter_mut()
            .find(|m| m.name == name && m.live)
            .map(|m| {
                let now = devices::millis() as u32;
                m.watch.renew(now);
                m.events_at = Some(now);
                let events: Vec<(u8, u8, u32)> = m
                    .events
                    .drain(..)
                    .map(|e| (e.slot, e.value, e.ms))
                    .collect();
                (events, core::mem::take(&mut m.lost))
            })
    };
    match taken {
        Some((events, lost)) => {
            println!(
                "{}",
                format_events(name, devices::millis() as u32, lost, &events)
            );
            println!("ok");
        }
        None => println!("err no such module"),
    }
}

/// The XOR of the CRCs of the modules that are on the board, `None` without modules: the short
/// program hash of the board search (the editor computes the same from the built modules).
pub fn program_crc() -> Option<u32> {
    let s = snap();
    let mut modules = s.modules.iter();
    let first = modules.next()?.crc;
    Some(modules.fold(first, |acc, m| acc ^ m.crc))
}
