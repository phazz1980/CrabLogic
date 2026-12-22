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
    format_debug_text, format_events, format_outputs, format_scope_line,
};
use esp_idf_svc::sys;

use super::spin::{Guard, Spin};
use super::{devices, free_heap, retain, MODCAPS};

/// Lines the journal keeps.
pub const JOURNAL_LINES: usize = 16;
/// Output events kept per module until an `ev` takes them.
pub const EVENTS: usize = 64;
/// Maximum simultaneously captured numeric channels (`scope`).
pub const SCOPE_CHANNELS: usize = 4;
/// Fixed ring buffer depth per scope channel (~512 B each, zero allocations in scan).
pub const SCOPE_SAMPLES: usize = 64;

#[derive(Debug, Clone, Copy, Default)]
struct ScopeSample {
    word: u32,
    ms: u32,
}

struct ScopeChannel {
    module: String,
    slot: usize,
    buf: [ScopeSample; SCOPE_SAMPLES],
    head: usize,
    len: usize,
    lost: u32,
    last_word: u32,
    has_last: bool,
}

impl ScopeChannel {
    fn new(module: String, slot: usize) -> Self {
        Self {
            module,
            slot,
            buf: [ScopeSample::default(); SCOPE_SAMPLES],
            head: 0,
            len: 0,
            lost: 0,
            last_word: 0,
            has_last: false,
        }
    }

    fn record(&mut self, word: u32, ms: u32) {
        if self.has_last && word == self.last_word {
            return;
        }
        self.has_last = true;
        self.last_word = word;
        let tail = (self.head + self.len) % SCOPE_SAMPLES;
        self.buf[tail] = ScopeSample { word, ms };
        if self.len == SCOPE_SAMPLES {
            self.head = (self.head + 1) % SCOPE_SAMPLES;
            self.lost = self.lost.saturating_add(1);
        } else {
            self.len += 1;
        }
    }

    fn drain(&mut self, out: &mut Vec<(u32, u32)>) -> u32 {
        out.clear();
        for i in 0..self.len {
            let s = self.buf[(self.head + i) % SCOPE_SAMPLES];
            out.push((s.word, s.ms));
        }
        self.head = 0;
        self.len = 0;
        core::mem::take(&mut self.lost)
    }
}

static SCOPE: Spin<[Option<ScopeChannel>; SCOPE_CHANNELS]> = Spin::new([None, None, None, None]);

/// Adds a numeric output to the fixed scope capture table.
pub fn scope_add(module: &str, slot: usize) {
    let mut channels = SCOPE.lock_wait();
    if channels
        .iter()
        .any(|c| c.as_ref().is_some_and(|ch| ch.module == module && ch.slot == slot))
    {
        println!("ok");
        return;
    }
    if let Some(empty) = channels.iter_mut().find(|c| c.is_none()) {
        *empty = Some(ScopeChannel::new(module.to_owned(), slot));
        println!("ok");
    } else {
        println!("err full");
    }
}

/// Removes a numeric output from the scope capture table.
pub fn scope_del(module: &str, slot: usize) {
    let mut channels = SCOPE.lock_wait();
    for entry in channels.iter_mut() {
        if entry
            .as_ref()
            .is_some_and(|ch| ch.module == module && ch.slot == slot)
        {
            *entry = None;
        }
    }
    println!("ok");
}

/// Clears all subscribed scope channels.
pub fn scope_clear() {
    let mut channels = SCOPE.lock_wait();
    for entry in channels.iter_mut() {
        *entry = None;
    }
    println!("ok");
}

/// Called from the scan path after updating `modules`: non-blocking, zero allocations.
pub fn record_scope(ms: u32, modules: &[ModuleView]) {
    let Some(mut channels) = SCOPE.try_lock() else {
        return;
    };
    for ch in channels.iter_mut().flatten() {
        if let Some(m) = modules.iter().find(|m| m.name == ch.module && m.live) {
            if let Some(&word) = m.outputs.get(ch.slot) {
                ch.record(word, ms);
            }
        }
    }
}

/// `scope read`: drains captured samples for all subscribed channels.
pub fn answer_scope_read() {
    let now_ms = devices::millis() as u32;
    let mut lines = Vec::new();
    {
        let mut channels = SCOPE.lock_wait();
        let mut samples = Vec::with_capacity(SCOPE_SAMPLES);
        for ch in channels.iter_mut().flatten() {
            let lost = ch.drain(&mut samples);
            if !samples.is_empty() || lost > 0 {
                lines.push(format_scope_line(&ch.module, ch.slot, now_ms, lost, &samples));
            }
        }
    }
    for line in lines {
        println!("{line}");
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
    pub name: String,
    /// It has an instance (`out`, `ev` answer for it).
    pub live: bool,
    pub len: usize,
    pub crc: u32,
    pub mode: &'static str,
    pub stats: Stats,
    /// The output words, copied every step.
    pub outputs: Vec<u32>,
    pub debug_text: Vec<Option<Vec<u8>>>,
    pub events: VecDeque<OutputEvent>,
    pub lost: u32,
}

impl ModuleView {
    pub fn new(name: String, live: bool, len: usize, crc: u32, mode: &'static str) -> Self {
        Self {
            name,
            live,
            len,
            crc,
            mode,
            stats: Stats::default(),
            outputs: Vec::new(),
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
    println!("caps=us,ev,bus,text,scope");
    println!("modcaps={MODCAPS}");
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

/// `out <name> <count>`.
pub fn answer_outputs(name: &str, count: usize) {
    let words = {
        let s = snap();
        s.modules
            .iter()
            .find(|m| m.name == name && m.live)
            .map(|m| m.outputs.clone())
    };
    match words {
        Some(words) => {
            println!("{}", format_outputs(&words, count));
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
            .find(|m| m.name == name && m.live)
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
