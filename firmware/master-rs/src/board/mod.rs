//! The board side of the Rust master (ESP-IDF): the kernel runs the modules stored in the
//! `crabmod` partition on WAMR, and the USB console takes the commands of the editor
//! (`crab_master_rs::protocol`).
//!
//! Two threads (`specs/fast-cycle`). The scan: a hardware timer on its core wakes it (`tick`, period
//! from the modules' `period_ms()`), it steps the modules, publishes what the debugger reads
//! (`snapshot`), then runs the commands handed to it and moves an upload one step further (a flash
//! sector erased or a chunk written). The thread `crab-io` (`io`) reads the port, answers the polls
//! of the debugger from the snapshot and writes every answer. Nothing is printed on its own:
//! every line is an answer to a command, module errors wait in the journal (`log`).
//! A module whose step failed stops (its outputs are safe) and starts again from its stored
//! image after a growing pause (`restart`).
//!
//! Commands: `put`, `list`, `info`, `tick`, `del`, `swap`, `reset`, `rmax`, `log`; live
//! data of a module: `in`, `param`, `out`, `ev`, `force`, `unforce`, `pins`.

mod analog;
mod bus;
mod coredump;
mod count;
mod devices;
mod engine;
mod eth;
mod flash;
mod i2c_send;
mod io;
mod modbus;
mod module_storage;
mod mqtt;
mod net;
mod netcmd;
mod netfind;
mod note_queue;
mod notes;
#[cfg(feature = "transient4-control")]
pub(crate) mod ota_boot;
#[cfg(feature = "transient4-control")]
pub(crate) mod ota_tls;
mod pcf;
mod projcopy;
mod pulse;
mod reboot;
mod recovery_config;
mod retain;
mod snapshot;
mod sparkplug;
mod spin;
mod tick;
mod uart;
pub(crate) mod usb;
mod watchdog;
mod web;
#[cfg(all(chip = "esp32c6", feature = "zigbee-rs"))]
pub mod zigbee_rs;

use std::time::{Duration, Instant};

use crab_kernel::bus::TopicKind;
use crab_kernel::engine::{Instance, Limits};
use crab_kernel::handle::Handle;
use crab_kernel::host::{ModuleHost, Word};
use crab_kernel::lease::{Fault, PinUse};
use crab_kernel::Kernel;
use crab_master_rs::boot_guard::{self, Counter, Reset};
use crab_master_rs::cycle::{self, Cycle};
use crab_master_rs::protocol::{
    format_bus_module, format_pin, format_topic, parse_command, Command, Event, ParseError,
    TuneAction, TuneArgs, MAX_SLOTS,
};
use crab_master_rs::restart::Restart;
use crab_master_rs::storage::extents::Address;
use crab_master_rs::storage::upload::Upload as Transfer;
use crab_master_rs::storage::{Area, Meta, PROJECT_AREA};
use crab_master_rs::wamr::{crab_mem, ExecutionMode};
use esp_idf_svc::sys;

use devices::BoardDevices;
use engine::{Image, Wamr, WamrInstance};
use module_storage::BoardStorage;

/// How often a growing overrun count goes to the journal, milliseconds.
const OVERRUN_NOTE_MS: u64 = 10_000;
/// Priority of the scan thread: above lwIP and the network tasks of the master, below Wi-Fi
/// and `esp_timer`.
const SCAN_PRIORITY: u8 = 20;
/// WAMR needs room on the native stack of the thread that runs the modules.
const RUNTIME_STACK: usize = 32 * 1024;
/// Bytes of a `put` chunk: fits the receive buffer of the USB driver.
const CHUNK: usize = 1024;
/// How long the next chunk of an upload is waited for.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(5);
/// Largest linear memory of one module, bytes.
const MAX_MEMORY: usize = 128 * 1024;
/// Most steps one `tick` runs.
#[cfg(feature = "selftest")]
const MAX_TICKS: u32 = 100_000;
/// What modules may use, as `modcaps=` names it, and the CPU the AOT images must be built for.
/// `math`, `tag_text` and `on_fault` are done by `crab-kernel` itself (its host and the pin leases).
/// `retain` and `retain_text` keep values in NVS (`retain.rs`); UART blocks: `uart.rs`; PCF8574 expanders: `pcf.rs`.
#[cfg(chip = "esp32c3")]
const MODCAPS: &str = "flashmod,abi5,aot,sparkplug,sparkplug_ncmd,sparkplug_text,bus,math,tag_text,on_fault,retain,retain_text,uart_format,uart_console,uart_input,pcf_expander,modbus,web,web_chart_series,restart,tune1,tune_mask32,journal1,rv32imc";
// C6 normally enables AOT; a WASM-only comparison build remains available.
#[cfg(all(chip = "esp32c6", feature = "c6-aot"))]
fn supports_aot() -> bool {
    extern "C" {
        fn crab_wamr_c6_xip_available() -> i32;
    }
    // The new C symbol also ensures a stale ESP-IDF component cannot link this build.
    unsafe { crab_wamr_c6_xip_available() != 0 }
}
#[cfg(not(all(chip = "esp32c6", feature = "c6-aot")))]
fn supports_aot() -> bool {
    !cfg!(chip = "esp32c6")
}
fn aot_caps_suffix() -> &'static str {
    if cfg!(chip = "esp32c6") && supports_aot() {
        ",aot"
    } else {
        ""
    }
}
#[cfg(all(chip = "esp32c6", feature = "zigbee-rs"))]
const MODCAPS: &str = "flashmod,abi5,sparkplug,sparkplug_ncmd,sparkplug_text,bus,math,tag_text,on_fault,retain,retain_text,uart_format,uart_console,uart_input,pcf_expander,modbus,web,web_chart_series,restart,zigbee,zbvirtual1,zbvirtual2,zbjoin60,zbreset1,tune1,tune_mask32,journal1,esp32c6";
#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs"), not(zigbee_sensor_probe)))]
const MODCAPS: &str = "flashmod,abi5,sparkplug,sparkplug_ncmd,sparkplug_text,bus,math,tag_text,on_fault,retain,retain_text,uart_format,uart_console,uart_input,pcf_expander,modbus,web,web_chart_series,restart,zigbee,zbjoin60,zbreset1,tune1,tune_mask32,journal1,esp32c6";
#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs"), zigbee_sensor_probe))]
const MODCAPS: &str = "flashmod,abi5,sparkplug,sparkplug_ncmd,sparkplug_text,bus,math,tag_text,on_fault,retain,retain_text,uart_format,uart_console,uart_input,pcf_expander,modbus,web,web_chart_series,restart,zigbee,zbsensorcfg1,zbprofile1,zbtherm1,zbthermhold1,zbthermset1,zbjoin60,zbreset1,tune1,tune_mask32,journal1,esp32c6";
/// Classic ESP32: AOT images from a wamrc built with Espressif's LLVM, pre-linked by the editor
/// (`crab-build/src/aot_xtensa.rs`) and run from flash through the instruction bus (`shim.c`).
#[cfg(chip = "esp32")]
const MODCAPS: &str = "flashmod,abi5,aot,sparkplug,sparkplug_ncmd,sparkplug_text,bus,math,tag_text,on_fault,retain,retain_text,uart_format,uart_console,uart_input,pcf_expander,modbus,web,web_chart_series,dac,restart,tune1,tune_mask32,journal1,xtensa-esp32";
/// ESP32-S3: AOT images from wamrc-esp (`--cpu=esp32s3`), pre-linked by the editor; no DAC.
#[cfg(chip = "esp32s3")]
const MODCAPS: &str = "flashmod,abi5,aot,sparkplug,sparkplug_ncmd,sparkplug_text,bus,math,tag_text,on_fault,retain,retain_text,uart_format,uart_console,uart_input,pcf_expander,modbus,web,web_chart_series,restart,tune1,tune_mask32,journal1,xtensa-esp32s3";

type Module = WamrInstance<ModuleHost<BoardDevices>>;

/// Heap a loaded module must leave free (see [`Master::load`]).
const HEAP_RESERVE: u32 = 16 * 1024;
/// Heap of a module besides its linear memory and image copy: the WAMR module and instance, the
/// execution environment with its stack, the host (estimate for the check before loading).
const MODULE_OVERHEAD: u32 = 12 * 1024;

/// The error of a module that does not fit with the reserve.
fn low_memory(need: u32, free: u32) -> String {
    format!(
        "не хватает памяти: модулю нужно около {need} Б и {HEAP_RESERVE} Б запаса мастеру, свободно {free} Б"
    )
}

fn free_heap() -> u32 {
    // SAFETY: no arguments, no state.
    unsafe { sys::esp_get_free_heap_size() }
}

/// A module of the master: its image in the storage and, if it started, its instance.
struct Slot {
    name: String,
    /// Physical location of the stored record (not a concatenated offset).
    at: Address,
    /// `None` for a module that did not start.
    handle: Option<Handle>,
    /// Stepped by `tick` only.
    paused: bool,
    steps: u32,
    faults: u32,
    /// The module's own fault counter (`faults()` export) as of the last step: the difference to
    /// the next read is added to `faults`.
    fault_seen: u32,
    last_us: u32,
    max_us: u32,
    /// Longest time between two steps, microseconds.
    period_max_us: u32,
    sum_us: u32,
    last_step: Option<u64>,
    /// Heap the instance took when it was loaded.
    heap: u32,
    /// When a failed module starts again.
    restart: Restart,
    /// Pins already reported as held by another module (once per pin).
    shared_pins: Vec<u8>,
    /// Event queue length set by `queue`; 0 for the default.
    queue: usize,
}

impl Slot {
    fn new(name: String, at: Address, handle: Option<Handle>, heap: u32) -> Self {
        Self {
            name,
            at,
            handle,
            paused: false,
            steps: 0,
            faults: 0,
            fault_seen: 0,
            last_us: 0,
            max_us: 0,
            period_max_us: 0,
            sum_us: 0,
            last_step: None,
            heap,
            restart: Restart::new(),
            shared_pins: Vec::new(),
            queue: 0,
        }
    }
}

/// A `put` between its header and the last chunk.
struct Upload {
    transfer: Transfer,
    last_rx: Instant,
}

/// The answer to a line that did not parse, as the C++ master gives it.
fn fallback(line: &str) -> &'static str {
    match line.split(' ').next().unwrap_or("") {
        "put" if line.len() > 3 => "bad put",
        "tick" if line.len() > 4 => "bad tick",
        "in" | "param" | "force" if line.contains(' ') => "bad index or type",
        "unforce" if line.contains(' ') => "bad index",
        "out" if line.contains(' ') => "bad count",
        "topic" | "queue" | "bus" => "bad bus command",
        "spdump" => "spdump <ms>",
        "pulsetest" => "pulsetest <pin>",
        "pulsebench" => "pulsebench <pin> <n>",
        "ev" | "reset" if line.contains(' ') => "no such module",
        _ => "unknown command",
    }
}

/// The only scan-thread handoff for authenticated OTA. No USB/TCP text
/// command can construct a request: it must carry the independently
/// verified fresh Current + signed CompactOffer admission token.
#[cfg(feature = "transient4-control")]
#[allow(dead_code)]
pub(crate) mod ota_admission {
    use crab_update::{
        live_admission::VerifiedLiveOffer,
        live_control::Mailbox,
        recovery::{Plan, Transaction},
        recovery_journal::Anchor,
    };
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
        time::{Duration, Instant},
    };
    pub(crate) struct Request {
        pub(super) permit: VerifiedLiveOffer,
        pub(super) response: Arc<Mailbox<Result<QuiescedUpdate, &'static str>>>,
        issued: Instant,
        cancelled: Arc<AtomicBool>,
    }
    pub(crate) struct QuiescedUpdate {
        pub plan: Plan,
        pub transaction: Transaction,
        pub old_anchor: Anchor,
        pub boot_id: u64,
        /// Own this guard until final stage/restart. Never resume logic on
        /// dropped/disconnected worker or unknown host CAS outcome.
        pub management: crab_master_rs::maintenance::ManagementGuard<'static>,
    }
    pub(crate) struct Sender(Arc<Mailbox<Request>>);
    pub(crate) struct ReceiverGate(Arc<Mailbox<Request>>);
    impl Sender {
        pub(crate) fn try_send(&self, request: Request) -> Result<(), ()> {
            self.0.try_post(request).map_err(|_| ())
        }
    }
    impl ReceiverGate {
        pub(super) fn take(&self) -> Option<Request> {
            self.0.try_take()
        }
    }
    pub(crate) fn channel() -> (Sender, ReceiverGate) {
        let slot = Arc::new(Mailbox::new());
        (Sender(slot.clone()), ReceiverGate(slot))
    }
    /// A disconnected/expired request may never stop a live scan later. If
    /// quiescence has actually begun, a failed worker still leaves it stopped.
    impl Request {
        pub(super) fn expired(&self) -> bool {
            self.cancelled.load(Ordering::Acquire) || self.issued.elapsed() > Duration::from_secs(5)
        }
    }
    pub(crate) struct Waiter {
        rx: Arc<Mailbox<Result<QuiescedUpdate, &'static str>>>,
        cancelled: Arc<AtomicBool>,
    }
    impl Waiter {
        pub(crate) fn wait(self) -> Result<QuiescedUpdate, &'static str> {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(30) {
                if let Some(result) = self.rx.try_take() {
                    return result;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err("admission worker timeout")
        }
    }
    impl Drop for Waiter {
        fn drop(&mut self) {
            self.cancelled.store(true, Ordering::Release);
        }
    }
    pub(crate) fn request(permit: VerifiedLiveOffer) -> (Request, Waiter) {
        let response = Arc::new(Mailbox::new());
        let rx = response.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        (
            Request {
                permit,
                response,
                issued: Instant::now(),
                cancelled: cancelled.clone(),
            },
            Waiter { rx, cancelled },
        )
    }
    pub(super) struct Runtime {
        pub anchor: Anchor,
        pub boot_id: u64,
        pub receiver: ReceiverGate,
    }
}

struct Master {
    wamr: Wamr,
    kernel: Kernel<Module, BoardDevices>,
    storage: BoardStorage,
    slots: Vec<Slot>,
    upload: Option<Upload>,
    quiesced: bool,
    #[cfg(feature = "transient4-control")]
    ota: Option<ota_admission::Runtime>,
    started: Instant,
    /// Grows whenever modules start or go: the snapshot is rebuilt then.
    layout: u32,
    /// Bad resets in a row before this start; at [`boot_guard::SAFE_AFTER`] the stored modules
    /// are not started (safe mode).
    bad_boots: u32,
    /// Timing of the scan.
    cycle: Cycle,
    /// Overruns already reported to the journal, and when.
    overruns_noted: u32,
    overruns_noted_at: u64,
}

/// The boot loop counter: in RTC memory, which keeps its contents over every reset but a power-on.
#[link_section = ".rtc_noinit.crab_boot"]
static mut BOOT_COUNTER: Counter = Counter { magic: 0, bad: 0 };

/// Counts this start in [`BOOT_COUNTER`]; returns the bad resets in a row.
fn count_boot() -> u32 {
    // SAFETY: a plain query of ESP-IDF.
    let why = match unsafe { sys::esp_reset_reason() } {
        sys::esp_reset_reason_t_ESP_RST_POWERON => Reset::PowerOn,
        sys::esp_reset_reason_t_ESP_RST_TASK_WDT
        | sys::esp_reset_reason_t_ESP_RST_INT_WDT
        | sys::esp_reset_reason_t_ESP_RST_WDT
        | sys::esp_reset_reason_t_ESP_RST_PANIC => Reset::Bad,
        _ => Reset::Other,
    };
    // SAFETY: called once, from the runtime thread, before anything else touches the counter.
    // Volatile copy in and out: the optimizer must not shrink `magic` (only ever 0 or MAGIC) to a
    // bit, or the garbage of RTC memory passes for a valid counter.
    unsafe {
        let p = core::ptr::addr_of_mut!(BOOT_COUNTER);
        let mut counter = p.read_volatile();
        let bad = counter.boot(why);
        p.write_volatile(counter);
        bad
    }
}

/// Isolated link probe for the actual pre-authorized supervisor mount.
/// No production entry point calls this; caller must supply the live,
/// verified lease and exclusive ownership.
#[cfg(feature = "transient4-storage")]
pub(crate) unsafe fn probe_storage_boot(
    stamp: crab_master_rs::storage::extents::Stamp,
    authority: Box<dyn crab_master_rs::storage::extents::Authority>,
) -> Result<(), String> {
    std::hint::black_box(Master::quiesce_for_ota as *const ());
    let store = unsafe { BoardStorage::open_leased(stamp, authority)? };
    let mut master = Master::new_with_storage(Wamr::new()?, store)?;
    master
        .quiesce(Duration::from_secs(2))
        .map_err(str::to_owned)?;
    if !master.revoke_storage() {
        return Err("live flash view".into());
    }
    Ok(())
}

/// Genuine finite autonomous scan on disposable, exact synthetic images.
/// No I/O thread or network service is started; only generator/counter
/// compiler output is admitted. Never linked in ordinary release builds.
#[cfg(feature = "transient4-runtime-test")]
pub(crate) unsafe fn probe_storage_runtime(
    stamp: crab_master_rs::storage::extents::Stamp,
    authority: Box<dyn crab_master_rs::storage::extents::Authority>,
    wasm: &[u8],
    aot: &[u8],
    project: &[u8],
) -> Result<(), String> {
    use crab_master_rs::storage::extents::Region;
    let store = unsafe { BoardStorage::open_leased(stamp, authority)? };
    if store.areas().count() != 3 {
        return Err("unexpected synthetic module count".into());
    }
    for (name, region, mode, expected) in [
        (
            "lab_wasm",
            Region::Permanent,
            ExecutionMode::Interpreter,
            wasm,
        ),
        ("lab_aot", Region::Leased, ExecutionMode::AotXip, aot),
        (
            PROJECT_AREA,
            Region::Permanent,
            ExecutionMode::Interpreter,
            project,
        ),
    ] {
        let (at, area) = store
            .areas()
            .find(|(_, a)| a.meta.name == name)
            .ok_or("missing fixture")?;
        if at.region != region
            || area.meta.mode != mode
            || !area.meta.allow.is_empty()
            || area.meta.len != expected.len()
            || area.meta.crc != crab_master_rs::storage::crc32(expected)
        {
            return Err("unexpected synthetic metadata".into());
        }
        let view = unsafe { store.mapped(at, area) }.ok_or("synthetic map")?;
        if view.as_slice() != expected {
            return Err("synthetic bytes differ".into());
        }
    }
    let mut master = Master::new_with_storage(Wamr::new()?, store)?;
    if master.slots.len() != 2
        || master.slots.iter().any(|s| s.handle.is_none())
        || !projcopy::lab_matches(project)
    {
        return Err("module/project startup failed".into());
    }
    println!(
        "TR4_AUTONOMOUS_MOUNT boot={} modules=2 capacity={} project={} bytes",
        stamp.boot_id,
        master.storage.capacity(),
        project.len()
    );
    let period = master.wanted_period();
    let (mut ticker, error) = tick::Ticker::new(period);
    if error.is_some() {
        return Err("runtime ticker initialization failed".into());
    }
    watchdog::set_period(period);
    let mut changes = 0u32;
    let mut prior = None;
    for _ in 0..100 {
        ticker.wait();
        watchdog::feed();
        master.scan(period);
        master.publish();
        let mut values = Vec::new();
        for slot in &master.slots {
            let m = slot
                .handle
                .and_then(|h| master.kernel.get(h))
                .ok_or("module stopped")?;
            if slot.faults != 0 || slot.restart.waiting() {
                return Err("synthetic scan fault".into());
            }
            values.push(m.host().outputs.iter().map(|w| w.0).collect::<Vec<_>>());
        }
        if values.len() != 2 || values[0].is_empty() || values[0] != values[1] {
            return Err("interpreter/AOT output mismatch".into());
        }
        if prior.as_ref().is_some_and(|p| p != &values[0]) {
            changes += 1;
        }
        prior = Some(values.remove(0));
    }
    if changes < 5 || master.slots.iter().any(|s| s.steps != 100) {
        return Err("generator/counter did not execute".into());
    }
    println!(
        "TR4_AUTONOMOUS_SCAN boot={} steps=100 each changes={} outputs={:?}",
        stamp.boot_id, changes, prior
    );
    drop(ticker);
    // Real quiesce first: must drop both AOT and actual project map.
    if master.storage.no_views() {
        return Err("expected live mapping owners".into());
    }
    master
        .quiesce(Duration::from_secs(2))
        .map_err(str::to_owned)?;
    if !master.storage.no_views() || !master.revoke_storage() {
        return Err("live flash view at revoke".into());
    }
    println!("TR4_AUTONOMOUS_REVOKED boot={} maps=0", stamp.boot_id);
    Ok(())
}

impl Master {
    #[cfg_attr(feature = "transient4-control", optimize(size))]
    fn new() -> Result<Self, String> {
        Self::new_with_storage(Wamr::new()?, BoardStorage::open()?)
    }

    #[cfg_attr(feature = "transient4-control", optimize(size))]
    fn new_with_storage(wamr: Wamr, storage: BoardStorage) -> Result<Self, String> {
        let mut master = Self {
            wamr,
            kernel: Kernel::new(),
            storage,
            slots: Vec::new(),
            upload: None,
            quiesced: false,
            #[cfg(feature = "transient4-control")]
            ota: None,
            started: Instant::now(),
            layout: 0,
            bad_boots: {
                watchdog::take_trip();
                count_boot()
            },
            cycle: Cycle::new(crab_kernel::abi::DEFAULT_PERIOD_MS),
            overruns_noted: 0,
            overruns_noted_at: 0,
        };
        let safe = boot_guard::safe(master.bad_boots);
        if safe {
            println!(
                "safe mode: reset by watchdog {} times, modules are not started",
                master.bad_boots
            );
        }
        let stored: Vec<(String, Address)> = master
            .storage
            .winners()
            .filter(|(_, a)| !a.is_project())
            .map(|(at, a)| (a.meta.name.clone(), at))
            .collect();
        master.publish_project();
        for (name, at) in stored {
            if safe {
                master.slots.push(Slot::new(name, at, None, 0));
                continue;
            }
            if let Err(e) = master.start(at, true) {
                master.log(&name, &e);
                master.slots.push(Slot::new(name, at, None, 0));
            }
        }
        Ok(master)
    }

    /// Hands the stored copy of the project (if any) to `crab-io`, which answers `proj read`.
    fn publish_project(&self) {
        let copy = self.storage.project().and_then(|(at, a)| {
            // SAFETY: the area stays until a newer copy is published (`chunk`, `delete`), and
            // `projcopy` is only read under its lock.
            unsafe { self.storage.mapped(at, a) }.map(|b| (b, a.meta.crc))
        });
        projcopy::publish(copy);
    }

    fn log(&mut self, name: &str, text: &str) {
        let ms = self.started.elapsed().as_millis() as u32;
        snapshot::log(ms, format!("[{name}] {text}"));
    }

    fn slot(&self, name: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.name == name)
    }

    /// Loads the image of an area; returns the instance and the heap it took.
    ///
    /// A module never takes the last of the heap: the rest of the firmware (std's thread locals,
    /// Wi-Fi, lwIP) aborts on a failed allocation, so a load that would leave less than
    /// [`HEAP_RESERVE`] is refused before it starts, and one that did is undone
    /// (`specs/safety-audit`, item 9).
    fn load(&self, at: Address, area: &Area) -> Result<(Module, u32), String> {
        if !supports_aot() && area.meta.mode == ExecutionMode::AotXip {
            return Err("ESP32-C6 поддерживает только WASM".to_owned());
        }
        let caps = sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT;
        let before = unsafe { sys::heap_caps_get_free_size(caps) } as u32;
        let copy = match area.meta.mode {
            ExecutionMode::Interpreter => area.meta.len as u32,
            ExecutionMode::AotXip => 0,
        };
        // SAFETY: an area is reused only after the module that runs from it is gone
        // (`put` and `del` drop the instance first).
        let bytes = unsafe { self.storage.mapped(at, area) }
            .ok_or_else(|| "образ модуля выходит за раздел crabmod".to_owned())?;
        let mut memory = area.meta.memory;
        if memory == 0 && area.meta.mode == ExecutionMode::Interpreter {
            memory = crab_mem(bytes.as_slice()).unwrap_or(0);
        }
        let linear = if memory == 0 && area.meta.mode == ExecutionMode::Interpreter {
            crab_master_rs::wamr::declared_memory(bytes.as_slice())
                .ok_or_else(|| "не удалось определить память WASM".to_owned())?
        } else {
            memory
        };
        if linear as usize > MAX_MEMORY {
            return Err(format!(
                "память модуля {linear} Б превышает лимит {MAX_MEMORY} Б"
            ));
        }
        let need = linear.saturating_add(copy).saturating_add(MODULE_OVERHEAD);
        if before < need.saturating_add(HEAP_RESERVE) {
            return Err(low_memory(need, before));
        }
        let largest = unsafe { sys::heap_caps_get_largest_free_block(caps) } as u32;
        let block = linear.max(copy);
        if largest < block {
            return Err(format!(
                "нет непрерывного блока {block} Б, крупнейший {largest} Б, свободно {before} Б"
            ));
        }
        let image = match area.meta.mode {
            ExecutionMode::Interpreter => {
                // A failed Rust allocation aborts the firmware: the copy is reserved first, so
                // a module that does not fit is an error, not a restart (`specs/safety-audit`).
                let mut copy = Vec::new();
                copy.try_reserve_exact(bytes.len()).map_err(|_| {
                    format!(
                        "не хватает памяти для образа модуля ({} байт, свободно {})",
                        bytes.len(),
                        free_heap()
                    )
                })?;
                copy.extend_from_slice(bytes.as_slice());
                Image::Wasm(copy)
            }
            ExecutionMode::AotXip => Image::AotXip(bytes),
        };
        let limits = Limits {
            max_memory: MAX_MEMORY,
            ..Limits::default()
        };
        let host = ModuleHost::new(BoardDevices::default(), 0);
        let mut module = self
            .wamr
            .load_image(image, memory, &area.allow_list(), limits, host)?;
        if module.watch_step {
            module.host_mut().observe(false);
        }
        let after = unsafe { sys::heap_caps_get_free_size(caps) } as u32;
        if after < HEAP_RESERVE {
            drop(module);
            return Err(low_memory(before.saturating_sub(after), before));
        }
        Ok((module, before.saturating_sub(after)))
    }

    /// Replaces a running module: the old instance is freed first (its buses go free for the
    /// `init` of the new one) but keeps its outputs, the new one is loaded, and if that fails
    /// the old image is put back. Returns the new handle and heap, or the error of the new load
    /// (`err` when the caller already has one, e.g. not enough memory); the old version then runs
    /// again, or the module is stopped if even that failed.
    fn load_without_old(
        &mut self,
        old: Handle,
        index: usize,
        at: Address,
        area: &Area,
        mut err: Option<String>,
    ) -> Result<(Handle, u32), String> {
        let name = area.meta.name.clone();
        let Ok(evicted) = self.kernel.evict(old) else {
            return Err(err.unwrap_or_else(|| "нет такого модуля".to_owned()));
        };
        if err.is_some() {
            self.log(
                &name,
                "не хватило памяти рядом со старой версией: старая выгружена на время загрузки",
            );
        }
        let evicted = match self.load(at, area) {
            Ok((module, heap)) => match self.kernel.restore(evicted, module) {
                Ok(h) => return Ok((h, heap)),
                Err(e) => {
                    self.slots[index].handle = None;
                    return Err(e);
                }
            },
            Err(e) => {
                err.get_or_insert(e);
                evicted
            }
        };
        let previous_at = self.slots[index].at;
        let previous = self.storage.area(previous_at).cloned();
        match previous.map(|a| self.load(previous_at, &a)) {
            Some(Ok((module, heap))) => match self.kernel.restore(evicted, module) {
                Ok(h) => {
                    self.slots[index].handle = Some(h);
                    self.slots[index].heap = heap;
                }
                Err(_) => self.slots[index].handle = None,
            },
            _ => {
                self.kernel.abandon(evicted);
                self.slots[index].handle = None;
            }
        }
        Err(err.unwrap_or_default())
    }

    /// Starts the module of the area at `at`. A running module with the same name is replaced
    /// without touching its outputs; if the new one does not start, the old one keeps running.
    /// `by_hand` (upload, `swap`, `reset`, boot) starts the restart policy afresh; a restart by
    /// the policy keeps its pause growth, fault count, pause flag and reported pins.
    fn start(&mut self, at: Address, by_hand: bool) -> Result<(), String> {
        if self.quiesced {
            return Err("update quiesced".into());
        }
        // Loading and starting a module is long and known: the scan watchdog waits longer.
        watchdog::hold(watchdog::HOLD_MS);
        let area = self
            .storage
            .area(at)
            .cloned()
            .ok_or_else(|| "образ модуля не найден".to_owned())?;
        let index = self.slot(&area.meta.name);
        let running = index.and_then(|i| self.slots[i].handle);
        let queue = index.map_or(0, |i| self.slots[i].queue);
        // A running module is freed before the new one loads: the new `init` runs during the load
        // and takes buses (UART, SPI, counters) the old instance still holds until it is dropped.
        let (handle, heap) = match (running, index) {
            (Some(old), Some(i)) => self.load_without_old(old, i, at, &area, None)?,
            _ => match self.load(at, &area) {
                Ok((module, heap)) => (self.kernel.add(module, &[], queue)?, heap),
                Err(e) => return Err(e),
            },
        };
        // From now on this version beats an older one at boot (see `Storage::open`).
        if !self.storage.mark_ran(at) {
            self.log(
                &area.meta.name,
                "не удалось отметить модуль как запускавшийся",
            );
        }
        let mut slot = Slot::new(area.meta.name, at, Some(handle), heap);
        slot.queue = queue;
        let now = devices::uptime_ms();
        if let Some(old) = index.map(|i| &mut self.slots[i]) {
            slot.restart = core::mem::take(&mut old.restart);
            if !by_hand {
                slot.faults = old.faults;
                slot.paused = old.paused;
                slot.shared_pins = core::mem::take(&mut old.shared_pins);
            }
        }
        if by_hand {
            slot.restart.started_by_hand(now);
        } else {
            slot.restart.started(now);
        }
        match index {
            Some(i) => self.slots[i] = slot,
            None => self.slots.push(slot),
        }
        self.layout = self.layout.wrapping_add(1);
        Ok(())
    }

    /// One step of a module with its statistics. An error stops the module until its restart,
    /// so every error goes to the journal (at most one per pause).
    /// In IRAM with the rest of the hot path (see `engine::native`).
    #[link_section = ".iram1.crab_step"]
    #[cfg_attr(feature = "transient4-control", optimize(speed))]
    fn step(&mut self, index: usize, dt_ms: u32) -> bool {
        let Some(handle) = self.slots[index].handle else {
            return false;
        };
        // Use the scan's monotonic microsecond clock for both timing and
        // event timestamps. A step needs only one start and one end read.
        let begin = tick::now_us();
        let leases_before = self.kernel.get_mut(handle).map_or(0, |m| {
            m.flags = m.host_mut().take_watch_flags();
            m.pending_masks = m.host_mut().take_watch_masks();
            let host = m.host_mut();
            host.now_ms = (begin / 1000) as u32;
            host.leases.len()
        });
        pcf::stepping(handle.index());
        let result = self.kernel.step(handle, dt_ms);
        let us = tick::now_us().saturating_sub(begin) as u32;
        // Faults the module counted itself (an index outside an array): added to the failures of the
        // slot. A counter below the last read means the module restarted from zero.
        let reported = self.kernel.get_mut(handle).map_or(0, |m| m.faults());
        let lines = self
            .kernel
            .get_mut(handle)
            .map(|m| core::mem::take(&mut m.host_mut().log))
            .unwrap_or_default();
        // Pins this step took: reported once when another module holds them too.
        let mut taken = Vec::new();
        if let Some(m) = self.kernel.get(handle) {
            let leases = &m.host().leases;
            if leases.len() > leases_before {
                taken = leases.iter().map(|l| l.pin()).collect();
            }
        }
        let shared: Vec<(u8, Handle)> = taken
            .into_iter()
            .filter(|p| !self.slots[index].shared_pins.contains(p))
            .filter_map(|p| Some((p, self.kernel.holder_of(p, handle)?)))
            .collect();
        let mut news = Vec::new();
        for (pin, other) in shared {
            let owner = self
                .slots
                .iter()
                .find(|s| s.handle == Some(other))
                .map_or("?", |s| s.name.as_str());
            news.push(format!("пин {pin} уже занят модулем «{owner}»"));
            self.slots[index].shared_pins.push(pin);
        }
        let slot = &mut self.slots[index];
        if let Some(last) = slot.last_step.replace(begin) {
            let period = begin.saturating_sub(last) as u32;
            slot.period_max_us = slot.period_max_us.max(period);
        }
        let seen = core::mem::replace(&mut slot.fault_seen, reported);
        let own = if reported >= seen {
            reported - seen
        } else {
            reported
        };
        slot.faults = slot.faults.wrapping_add(own);
        slot.steps = slot.steps.wrapping_add(1);
        slot.last_us = us;
        slot.max_us = slot.max_us.max(us);
        slot.sum_us = slot.sum_us.wrapping_add(us);
        if let Err(e) = &result {
            // Its expander outputs go safe with its pin outputs (the kernel ended the leases).
            pcf::release(handle.index());
            slot.faults = slot.faults.wrapping_add(1);
            let pause = slot.restart.failed(devices::uptime_ms());
            news.push(format!(
                "ошибка шага: {e}; перезапуск через {} с",
                pause.div_ceil(1000)
            ));
        }
        // The name is copied only when there is something to log: no heap work on a quiet step.
        if !lines.is_empty() || !news.is_empty() {
            let name = slot.name.clone();
            for line in lines.into_iter().chain(news) {
                self.log(&name, &line);
            }
        }
        result.is_ok()
    }

    /// A fresh instance of a module whose pause is over.
    fn restart_failed(&mut self, index: usize, now: u64) {
        let name = self.slots[index].name.clone();
        match self.start(self.slots[index].at, false) {
            Ok(()) => self.log(&name, "перезапущен после ошибки"),
            Err(e) => {
                // `started` ends the wait, `failed` begins the next one with a longer pause:
                // a module that does not start is not retried every scan.
                let restart = &mut self.slots[index].restart;
                restart.started(now);
                let pause = restart.failed(now);
                let text = format!(
                    "не удалось перезапустить: {e}; повтор через {} с",
                    pause.div_ceil(1000)
                );
                self.log(&name, &text);
            }
        }
    }

    #[cfg_attr(feature = "transient4-control", optimize(speed))]
    fn scan(&mut self, dt_ms: u32) {
        if self.quiesced {
            return;
        }
        for i in 0..self.slots.len() {
            let restart = &self.slots[i].restart;
            if restart.waiting() {
                let now = devices::uptime_ms();
                if restart.due(now) {
                    self.restart_failed(i, now);
                }
            } else if !self.slots[i].paused {
                self.step(i, dt_ms);
            }
        }
    }

    fn put(&mut self, name: String, len: usize, crc: u32, allow: String, memory: Option<u32>) {
        if self.upload.is_some() {
            println!("err busy");
            return;
        }
        let meta = Meta {
            name,
            len,
            crc,
            mode: ExecutionMode::Interpreter,
            memory: memory.unwrap_or(0),
            allow,
        };
        match Transfer::begin(&mut self.storage, meta) {
            Ok(transfer) => {
                self.upload = Some(Upload {
                    transfer,
                    last_rx: Instant::now(),
                })
            }
            Err(e) => println!("err {e}"),
        }
    }

    /// Moves an upload on between scans: one sector erased (the flash stops the CPU for the
    /// time of an erase, so not all at once), then `ready`; later the timeout of a chunk.
    fn upload_step(&mut self) {
        let Some(mut u) = self.upload.take() else {
            return;
        };
        if !u.transfer.ready() {
            match u.transfer.erase_step(&mut self.storage) {
                Ok(true) => {
                    // The parser switches before `ready` goes out.
                    io::with_input(|i| i.expect_body(u.transfer.meta().len, CHUNK));
                    println!("ready {CHUNK}");
                    u.last_rx = Instant::now();
                }
                Ok(false) => {}
                Err(e) => {
                    println!("err {e}");
                    let _ = u.transfer.cancel(&mut self.storage);
                    return;
                }
            }
        } else if u.last_rx.elapsed() > UPLOAD_TIMEOUT {
            println!("err timeout");
            io::with_input(|i| i.cancel_body());
            let _ = u.transfer.cancel(&mut self.storage);
            return;
        }
        self.upload = Some(u);
    }

    fn chunk(&mut self, data: &[u8]) {
        let Some(mut u) = self.upload.take() else {
            return;
        };
        let aot = u.transfer.received() == 0 && supports_aot();
        if let Err(e) = u.transfer.push(&mut self.storage, data, aot) {
            println!("err {e}");
            io::with_input(|i| i.cancel_body());
            let _ = u.transfer.cancel(&mut self.storage);
            return;
        }
        u.last_rx = Instant::now();
        println!("ack {}", u.transfer.received());
        if !u.transfer.complete() {
            self.upload = Some(u);
            return;
        }
        let name = u.transfer.meta().name.clone();
        let project = name == PROJECT_AREA;
        let old = if project {
            self.storage.project().map(|(at, _)| at)
        } else {
            self.slot(&name).map(|i| self.slots[i].at)
        };
        let at = match u.transfer.finish(&mut self.storage) {
            Ok(confirmed) => confirmed,
            Err(e) => {
                println!("err {e}");
                return;
            }
        };
        if project {
            // Data, not a module. Publish before freeing the old copy.
            if !self.storage.mark_ran(at) {
                self.storage.remove(at);
                println!("err project commit");
                return;
            }
            self.publish_project();
            if let Some(old) = old.filter(|&old| old != at) {
                self.storage.remove(old);
            }
            self.layout = self.layout.wrapping_add(1);
            println!("ok");
            return;
        }
        self.layout = self.layout.wrapping_add(1);
        let begin = Instant::now();
        let result = self.start(at, true);
        println!("swap_us={}", begin.elapsed().as_micros());
        match result {
            Ok(()) => {
                // The old instance is gone, so its image may go too.
                if let Some(old) = old.filter(|&old| old != at) {
                    self.storage.remove(old);
                }
                println!("ok");
            }
            Err(e) => {
                self.log(&name, &e);
                self.storage.remove(at);
                let old_runs = self
                    .slot(&name)
                    .is_some_and(|i| self.slots[i].handle.is_some());
                let note = if old_runs { ", old version runs" } else { "" };
                println!("err not started{note}: {e}");
            }
        }
    }

    fn delete(&mut self, name: &str) {
        if name == PROJECT_AREA {
            let Some(_) = self.storage.project() else {
                println!("err");
                return;
            };
            projcopy::publish(None);
            if !self.storage.remove_named(name) {
                self.publish_project();
                println!("err delete project");
                return;
            }
            self.layout = self.layout.wrapping_add(1);
            println!("ok");
            return;
        }
        let Some(index) = self.slot(name) else {
            println!("err");
            return;
        };
        let slot = self.slots.remove(index);
        if let Some(handle) = slot.handle {
            // Its outputs go to their safe state; the instance is dropped before its image.
            pcf::release(handle.index());
            drop(self.kernel.unload(handle));
        }
        if !self.storage.remove_named(name) {
            // Keep a stopped slot for the surviving winner; a failed flash
            // mutation is not a successful deletion.
            if let Some((at, a)) = self.storage.winners().find(|(_, a)| a.meta.name == name) {
                self.slots.push(Slot::new(a.meta.name.clone(), at, None, 0));
            }
            self.layout = self.layout.wrapping_add(1);
            println!("err delete module");
            return;
        }
        self.layout = self.layout.wrapping_add(1);
        println!("ok");
    }

    /// A one-way barrier at the scan boundary. Do not grant a flash lease
    /// based on this alone: a protected coordinator must also verify its
    /// own journal/boot evidence and stop every other lease-region user.
    /// If any stage fails, the runtime stays quiesced until reboot.
    #[cfg_attr(feature = "transient4-control", optimize(size))]
    fn quiesce(&mut self, timeout: Duration) -> Result<(), &'static str> {
        if self.quiesced {
            return Err("already quiesced");
        }
        self.quiesced = true;
        watchdog::hold(watchdog::HOLD_MS);
        let io_ok = io::freeze(timeout);
        let upload_ok = self
            .upload
            .take()
            .is_none_or(|u| u.transfer.cancel(&mut self.storage).is_ok());
        // Snapshot before module owners are released or Wi-Fi/MQTT leases expire.
        let config_ok = io_ok && recovery_config::save_snapshot().is_ok();

        // Even on a failure we release every known local module, not merely
        // the ones still represented in the editor slots.
        projcopy::publish(None);
        for s in &mut self.slots {
            s.handle = None;
        }
        let mut unload_ok = true;
        while let Some(&h) = self.kernel.handles().last() {
            pcf::release(h.index());
            match self.kernel.unload(h) {
                Some(module) => drop(module),
                None => {
                    unload_ok = false;
                    break;
                }
            }
        }
        self.layout = self.layout.wrapping_add(1);
        // Let the last already-issued raw I2C write finish before requesting
        // fresh PCF safe words (it might address the same chip).
        watchdog::hold(watchdog::HOLD_MS);
        let i2c_ok = i2c_send::drain(timeout);
        let safe_since = pcf::request_safe_all();
        let pcf_ok = pcf::await_safe_all(safe_since, timeout);
        watchdog::hold(watchdog::HOLD_MS);
        let retained_ok = retain::drain(timeout);
        let map_ok = self.storage.no_views();
        // This is an actual barrier check, not a wire or unsigned journal flag.
        for (ok, what) in [
            (io_ok, "command drain"),
            (upload_ok, "upload cancel"),
            (config_ok, "recovery config"),
            (
                unload_ok && self.kernel.handles().is_empty(),
                "module unload",
            ),
            (i2c_ok, "I2C drain"),
            (pcf_ok, "PCF safe write"),
            (retained_ok, "retained values"),
            (map_ok, "flash views"),
        ] {
            if !ok {
                return Err(what);
            }
        }
        Ok(())
    }

    /// The existing reboot remains best-effort. A future authenticated
    /// update coordinator must require quiesce(2s) == Ok and may not ignore
    /// failures or resume normal execution.
    /// Separate authenticated OTA entry: hold the existing network while
    /// all module/admission paths and background physical I/O quiesce.
    /// No normal reboot or ordinary scan acquires this lease.
    #[cfg(feature = "transient4-storage")]
    #[cfg_attr(feature = "transient4-control", optimize(size))]
    fn quiesce_for_ota(
        &mut self,
        timeout: Duration,
    ) -> Result<crab_master_rs::maintenance::ManagementGuard<'static>, &'static str> {
        if self.quiesced {
            return Err("already quiesced");
        }
        let link = net::hold_management().ok_or("no live management link")?;
        web::begin_freeze();
        modbus::begin_freeze();
        let result = self.quiesce(timeout);
        watchdog::hold(watchdog::HOLD_MS);
        let web_ok = web::finish_freeze(timeout);
        let modbus_ok = modbus::finish_freeze(timeout);
        result?;
        if !web_ok {
            return Err("web persistent state drain");
        }
        if !modbus_ok {
            return Err("Modbus physical port drain");
        }
        if !link.active(devices::uptime_ms() as u32) || !net::link_ready() {
            return Err("management link expired");
        }
        Ok(link)
    }

    #[cfg(feature = "transient4-control")]
    #[cfg_attr(feature = "transient4-control", optimize(size))]
    fn admit_live_ota(&mut self) {
        let Some(runtime) = self.ota.as_ref() else {
            return;
        };
        let anchor = runtime.anchor;
        let boot = runtime.boot_id;
        let Some(request) = runtime.receiver.take() else {
            return;
        };
        if request.expired() {
            let _ = request
                .response
                .try_post(Err("stale or cancelled update admission"));
            return;
        }
        let result = (|| {
            if self.quiesced {
                return Err("update already quiesced");
            }
            let (plan, transaction) = request
                .permit
                .consume(anchor, boot)
                .map_err(|_| "stale authenticated update offer")?;
            // Live network hold, all hardware/command/admission drains and
            // exclusive storage revoke on the actual scan thread. No
            // destructive operation has been authorized by this handoff.
            let management = self.quiesce_for_ota(Duration::from_secs(2))?;
            if !self.revoke_storage() {
                return Err("leased storage still mapped");
            }
            Ok(ota_admission::QuiescedUpdate {
                plan,
                transaction,
                old_anchor: anchor,
                boot_id: boot,
                management,
            })
        })();
        // Never block the scan thread on a worker; on failure after quiesce
        // remain stopped until authenticated recovery or explicit reset.
        let _ = request.response.try_post(result);
    }

    #[cfg(feature = "transient4-storage")]
    fn revoke_storage(&mut self) -> bool {
        self.quiesced && self.storage.revoke()
    }

    fn reboot(&mut self) -> ! {
        if let Err(why) = self.quiesce(Duration::from_millis(500)) {
            self.log("restart", &format!("quiescence incomplete: {why}"));
        }
        self.log("restart", "board restart requested");
        std::thread::sleep(Duration::from_millis(50));
        reboot::now()
    }

    fn restart(&mut self, name: &str) {
        let Some(index) = self.slot(name) else {
            println!("err");
            return;
        };
        match self.start(self.slots[index].at, true) {
            Ok(()) => println!("ok"),
            Err(e) => {
                self.log(name, &e);
                println!("err");
            }
        }
    }

    /// The host of a running module.
    fn host_of(&mut self, name: &str) -> Option<&mut ModuleHost<BoardDevices>> {
        let handle = self.slots[self.slot(name)?].handle?;
        Some(self.kernel.get_mut(handle)?.host_mut())
    }

    /// `in` and `param`: the editor sets a value of a module by its index.
    fn set_word(&mut self, name: &str, index: usize, word: u32, param: bool) {
        let Some(host) = self.host_of(name) else {
            println!("err no such module");
            return;
        };
        let words = if param {
            &mut host.params
        } else {
            &mut host.inputs
        };
        // Empty by default; a module reads 0 beyond the end.
        if words.len() < MAX_SLOTS {
            words.resize(MAX_SLOTS, Word::default());
        }
        words[index] = Word(word);
        println!("ok");
    }

    fn tune(&mut self, args: TuneArgs) -> Result<(bool, u32), &'static str> {
        let index = self.slot(&args.name).ok_or("no such module")?;
        let slot = &self.slots[index];
        let area = self.storage.area(slot.at).ok_or("no stored module")?;
        if area.meta.crc != args.crc {
            return Err("module crc mismatch");
        }
        if slot.paused || slot.restart.waiting() {
            return Err("module is not running");
        }
        let handle = slot.handle.ok_or("module is not running")?;
        let module = self.kernel.get_mut(handle).ok_or("module is not running")?;
        let ty = module.tune_type(args.slot)?;
        let host = module.host_mut();
        let words = &mut host.params;
        let presence = MAX_SLOTS + 2 * args.slot;
        let value = presence + 1;
        match args.action {
            TuneAction::Get => {
                if let Some(pair) = words.get(presence..=value) {
                    if pair[0].0 == 1 {
                        return Ok((true, pair[1].0));
                    }
                }
                Ok((false, 0))
            }
            TuneAction::Reset => {
                if let Some(pair) = words.get_mut(presence..=value) {
                    pair.fill(Word::default());
                    let active = words[MAX_SLOTS..].iter().step_by(2).any(|w| w.0 != 0);
                    host.tune_changed(active);
                }
                Ok((false, 0))
            }
            TuneAction::Set { ty: supplied, word } => {
                if supplied != ty {
                    return Err("parameter type mismatch");
                }
                if words.len() <= value {
                    words
                        .try_reserve_exact(value + 1 - words.len())
                        .map_err(|_| "out of memory")?;
                    words.resize(value + 1, Word::default());
                }
                words[value] = Word(word);
                words[presence] = Word(1);
                host.tune_changed(true);
                Ok((true, word))
            }
        }
    }

    fn force(&mut self, name: &str, index: usize, word: u32) {
        let Some(host) = self.host_of(name) else {
            println!("err no such module");
            return;
        };
        if host.force(index, Word(word)) {
            println!("ok");
        } else {
            println!("err bad index or type");
        }
    }

    /// `index` is `None` for all of them.
    fn unforce(&mut self, name: &str, index: Option<usize>) {
        let Some(host) = self.host_of(name) else {
            println!("err no such module");
            return;
        };
        match index {
            Some(i) if !host.unforce(i) => println!("err bad index"),
            Some(_) => println!("ok"),
            None => {
                host.unforce_all();
                println!("ok");
            }
        }
    }

    /// A fresh instance from the stored image: state, forced values and the pause are gone.
    fn reset(&mut self, name: &str) {
        let Some(index) = self.slot(name).filter(|&i| self.slots[i].handle.is_some()) else {
            println!("err no such module");
            return;
        };
        match self.start(self.slots[index].at, true) {
            Ok(()) => println!("ok"),
            Err(e) => {
                self.log(name, &e);
                println!("err not started (see log)");
            }
        }
    }

    /// Outputs every running module holds, then the levels the pins are driven to.
    fn pins(&self) {
        let out = devices::out_register();
        for s in &self.slots {
            let Some(host) = s.handle.and_then(|h| self.kernel.get(h)).map(|m| m.host()) else {
                continue;
            };
            for lease in host.leases.iter() {
                let (pin, use_) = (lease.pin(), lease.use_());
                let word = match use_ {
                    PinUse::Out => "out",
                    PinUse::Pwm => "pwm",
                    PinUse::Dac => "dac",
                };
                let value;
                let fault = match lease.fault() {
                    Fault::Low => "0",
                    Fault::High => "1",
                    Fault::Hold => "hold",
                    Fault::Value(code) => {
                        value = code.to_string();
                        value.as_str()
                    }
                };
                let level = (use_ == PinUse::Out && pin < 32).then(|| out >> pin & 1 != 0);
                println!("{}", format_pin(pin, &s.name, word, fault, level));
            }
        }
        println!("out={out:08x}");
        // The codes the DAC outputs (`-` for a channel not set up).
        #[cfg(chip = "esp32")]
        {
            let code = |pin| analog::dac_code(pin).map_or("-".to_string(), |c| c.to_string());
            println!("dac={},{}", code(25), code(26));
        }
        println!("end");
    }

    /// `tick`: steps a module by hand (test builds only).
    #[cfg(feature = "selftest")]
    fn tick(&mut self, name: &str, count: u32, dt_ms: u32) {
        let Some(index) = self.slot(name) else {
            println!("err no such module");
            return;
        };
        if count > MAX_TICKS {
            println!("err bad tick");
            return;
        }
        self.slots[index].paused = true;
        // A module waiting for its restart has a broken instance: not stepped.
        let ok = self.slots[index].handle.is_some()
            && !self.slots[index].restart.waiting()
            && (0..count).all(|_| self.step(index, dt_ms));
        println!("{}", if ok { "ok" } else { "err step failed" });
    }

    /// `bus`: the queues of the modules, then the topics.
    fn bus(&self) {
        let bus = self.kernel.bus();
        for s in &self.slots {
            let Some(h) = s.handle else { continue };
            let cap = bus.queue_cap(h).unwrap_or(0);
            println!("{}", format_bus_module(&s.name, cap, bus.lost(h)));
        }
        for t in bus.topics() {
            println!(
                "{}",
                format_topic(
                    t.name,
                    t.kind == TopicKind::State,
                    t.max_len,
                    t.refused,
                    t.last
                )
            );
        }
        println!("ok");
    }

    fn topic(&mut self, name: &str, state: bool, max_len: usize) {
        let kind = if state {
            TopicKind::State
        } else {
            TopicKind::Event
        };
        match self.kernel.bus_mut().configure(name, kind, max_len) {
            Ok(()) => println!("ok"),
            Err(_) => println!("err too many topics"),
        }
    }

    fn queue(&mut self, name: &str, cap: usize) {
        let Some(index) = self.slot(name) else {
            println!("err no such module");
            return;
        };
        self.slots[index].queue = cap;
        if let Some(h) = self.slots[index].handle {
            self.kernel.bus_mut().set_queue(h, cap);
        }
        println!("ok");
    }

    fn command(&mut self, line: &str) {
        if self.quiesced {
            return;
        }
        match parse_command(line) {
            Ok(Command::Put {
                name,
                len,
                crc32,
                allow,
                memory,
            }) => self.put(name, len, crc32, allow, memory),
            // Answered by `crab-io`; here only if handed over anyway.
            Ok(Command::List) => snapshot::answer_list(),
            Ok(Command::Info) => snapshot::answer_info(),
            // Test hooks that run steps and replace inputs by hand: test builds only (`selftest`).
            #[cfg(feature = "selftest")]
            Ok(Command::Tick { name, count, dt_ms }) => self.tick(&name, count, dt_ms),
            #[cfg(not(feature = "selftest"))]
            Ok(Command::Tick { .. } | Command::SetInput { .. }) => {
                println!("err selftest is not in this build")
            }
            Ok(Command::Delete { name }) => self.delete(&name),
            Ok(Command::Swap { name }) => self.restart(&name),
            Ok(Command::ResetMax) => {
                for s in &mut self.slots {
                    s.max_us = 0;
                    s.period_max_us = 0;
                }
                self.cycle.reset_stats();
                println!("ok");
            }
            #[cfg(feature = "selftest")]
            Ok(Command::SetInput { name, index, word }) => self.set_word(&name, index, word, false),
            Ok(Command::SetParam { name, index, word }) => self.set_word(&name, index, word, true),
            Ok(Command::Tune { request, args }) => match args.and_then(|args| self.tune(args)) {
                Ok((on, word)) => println!("tune {request} ok {} {word:08x}", u8::from(on)),
                Err(reason) => println!("tune {request} err {reason}"),
            },
            Ok(Command::Outputs { name, count }) => snapshot::answer_outputs(&name, count),
            Ok(Command::DebugText { name, slot }) => snapshot::answer_debug_text(&name, slot),
            Ok(Command::Events { name }) => snapshot::answer_events(&name),
            Ok(Command::ScopeAdd { name, slot }) => snapshot::scope_add(&name, slot),
            Ok(Command::ScopeDel { name, slot }) => snapshot::scope_del(&name, slot),
            Ok(Command::ScopeClear) => snapshot::scope_clear(),
            Ok(Command::ScopeMask {
                name,
                numbers,
                bits,
            }) => snapshot::scope_mask(&name, numbers, bits),
            Ok(Command::ScopeRead) => snapshot::answer_scope_read(),
            Ok(Command::WatchSelect {
                name,
                crc,
                numbers,
                texts,
            }) => snapshot::watch_select(&name, crc, numbers, texts),
            Ok(Command::Force { name, index, word }) => self.force(&name, index, word),
            Ok(Command::Unforce { name, index }) => self.unforce(&name, index),
            Ok(Command::Reset { name }) => self.reset(&name),
            Ok(Command::Pins) => self.pins(),
            Ok(Command::SpDump { ts_ms }) => sparkplug::dump(ts_ms),
            #[cfg(feature = "selftest")]
            Ok(Command::PulseTest { pin }) => pulse::self_test(pin),
            #[cfg(feature = "selftest")]
            Ok(Command::PulseBench { pin, runs }) => pulse::bench(pin, runs),
            #[cfg(not(feature = "selftest"))]
            Ok(Command::PulseTest { .. } | Command::PulseBench { .. }) => {
                println!("err selftest is not in this build")
            }
            Ok(Command::Topic {
                name,
                state,
                max_len,
            }) => self.topic(&name, state, max_len),
            Ok(Command::Queue { name, cap }) => self.queue(&name, cap),
            Ok(Command::Bus) => self.bus(),
            Ok(Command::Log) => snapshot::answer_log(),
            Ok(Command::Journal(on)) => snapshot::answer_trace(on),
            // Answered by `crab-io`; here only if handed over anyway.
            Ok(Command::CoreInfo) => coredump::answer_info(),
            Ok(Command::CoreRead { offset }) => coredump::answer_read(offset),
            Ok(Command::CoreErase) => coredump::answer_erase(),
            // Answered by `crab-io`; here only if handed over anyway.
            Ok(Command::ProjInfo) => projcopy::answer_info(),
            Ok(Command::ProjRead { offset }) => projcopy::answer_read(offset),
            // Never a panic in the scan: the test crash is made by `crab-io` only.
            // Only test builds crash on purpose (in `crab-io`); a released master refuses it.
            Ok(Command::SelfTestPanic) => println!("err selftest is not in this build"),
            // Handled by `crab-io` (USB only); here only if handed over anyway.
            Ok(Command::NetKey(_)) => println!("err netkey only over USB"),
            Ok(Command::NetOpen(_)) => println!("err netopen only over USB"),
            // Handled by `crab-io`; here only if handed over anyway.
            Ok(Command::Name(_)) => println!("err name is handled by the io thread"),
            Ok(Command::ConsoleIn(_)) => println!("err tin is handled by the io thread"),
            // A hang of the scan on purpose: the scan watchdog must restart the board.
            #[cfg(feature = "selftest")]
            Ok(Command::SelfTestHang) => {
                println!("ok");
                // The normal deadline, not the longer one commands get.
                watchdog::feed();
                loop {
                    core::hint::spin_loop();
                }
            }
            #[cfg(not(feature = "selftest"))]
            Ok(
                Command::SelfTestHang | Command::SelfTestPwm { .. } | Command::SelfTestDac { .. },
            ) => {
                println!("err selftest is not in this build")
            }
            #[cfg(feature = "selftest")]
            Ok(Command::SelfTestPwm { pin, hz, pin2 }) => {
                if count::selftest_pwm(pin, hz, pin2) {
                    println!("ok");
                } else {
                    println!("err pwm not started");
                }
            }
            #[cfg(feature = "selftest")]
            Ok(Command::SelfTestDac { pin, code }) => {
                #[cfg(chip = "esp32")]
                match analog::selftest_dac(pin.clamp(0, 255) as u8, code.clamp(0, 255) as u8) {
                    Some((raw, mv)) => println!("ok raw={raw} mv={mv}"),
                    None => println!("err no dac on this pin"),
                }
                #[cfg(not(chip = "esp32"))]
                {
                    let _ = (pin, code);
                    println!("err no dac on this chip");
                }
            }
            // The answers the editor knows from the C++ master.
            Err(
                e @ (ParseError::BadIndexOrType
                | ParseError::BadIndex
                | ParseError::BadCount
                | ParseError::BadBus),
            ) => {
                println!("err {e}")
            }
            Err(_) => println!("err {}", fallback(line)),
        }
    }

    /// The period the running modules ask for (the shortest).
    fn wanted_period(&self) -> u32 {
        cycle::period_of(
            self.slots
                .iter()
                .filter(|s| !s.paused && !s.restart.waiting())
                .filter_map(|s| s.handle.and_then(|h| self.kernel.get(h)))
                .map(|m| m.period_ms()),
        )
    }

    /// Overruns go to the journal at most every [`OVERRUN_NOTE_MS`] while they grow.
    fn note_overruns(&mut self) {
        let over = self.cycle.overruns;
        if over < self.overruns_noted {
            // `rmax` cleared the count.
            self.overruns_noted = over;
            return;
        }
        if over == self.overruns_noted {
            return;
        }
        let now = devices::uptime_ms();
        if now < self.overruns_noted_at + OVERRUN_NOTE_MS {
            return;
        }
        let text = format!(
            "шаг дольше периода {} мс: переполнений {} (+{})",
            self.cycle.period_ms(),
            over,
            over.wrapping_sub(self.overruns_noted)
        );
        self.overruns_noted = over;
        self.overruns_noted_at = now;
        self.log("cycle", &text);
    }

    /// Everything between two steps: the commands handed over by `crab-io`, the upload, notes of
    /// the network.
    fn between_steps(&mut self) {
        if self.quiesced {
            return;
        }
        let events = io::take_for_scan();
        if !events.is_empty() || self.upload.is_some() {
            // Commands and image chunks may write flash: longer than a step may take.
            watchdog::hold(watchdog::HOLD_MS);
        }
        for event in events {
            match event {
                Event::Line(line) => self.command(&line),
                Event::Chunk(data) => self.chunk(&data),
            }
        }
        self.upload_step();
        #[cfg(feature = "transient4-storage")]
        if self.upload.is_none() && self.storage.needs_reclaim() {
            watchdog::hold(watchdog::HOLD_MS);
            let _ = self.storage.reclaim_one();
        }
        for text in net::take_notes() {
            self.log("net", &text);
        }
        for text in eth::take_notes() {
            self.log("eth", &text);
        }
        for text in mqtt::take_notes() {
            self.log("mqtt", &text);
        }
        for (source, text) in notes::take() {
            self.log(source, &text);
        }
        self.note_overruns();
    }

    /// Publishes what the debugger reads; skipped (one step later) when `crab-io` holds the
    /// snapshot just now: the scan never waits for it. Nothing is allocated unless modules started
    /// or went since the last time.
    #[link_section = ".iram1.crab_publish"]
    fn publish(&mut self) {
        let Some(mut snap) = snapshot::SNAP.try_lock() else {
            return;
        };
        if snap.layout != self.layout {
            self.rebuild(&mut snap);
        }
        let capture_ms = devices::millis() as u32;
        let snapshot::Snapshot {
            modules, capture, ..
        } = &mut *snap;
        for (index, (view, s)) in modules.iter_mut().zip(&self.slots).enumerate() {
            let module = s.handle.and_then(|h| self.kernel.get_mut(h));
            let mut st = snapshot::Stats {
                run: s.handle.is_some() && !s.restart.waiting(),
                steps: s.steps,
                restarts: s.restart.restarts(),
                last_us: s.last_us,
                max_us: s.max_us,
                period_max_us: s.period_max_us,
                sum_us: s.sum_us,
                heap: s.heap,
                ..Default::default()
            };
            if let Some(m) = module {
                st.mem = m.memory_len();
                // A just-changed subscription has no valid sample yet. Publish
                // only after the next scan runs with the new mask.
                let changed = m.supports_watch_mask()
                    && m.host_mut()
                        .select_watch(view.selection.0, view.selection.1);
                let sampled =
                    !changed && m.flags & 4 != 0 && st.steps != view.stats.steps && st.run;
                let was_ready = view.watch.ready;
                let active = !m.watch_step || view.watch.advance(capture_ms, sampled);
                if !m.watch_step {
                    view.watch.ready = true;
                }
                let host = m.host_mut();
                host.observe(active);
                if active {
                    host.event_mask = view.event_mask(capture_ms);
                }
                if view.watch.ready {
                    view.sample_ms = capture_ms;
                    if view.capturing(capture_ms) {
                        view.capture_changes(index, capture_ms, &host.outputs, capture);
                    }
                    if view.selection.0 == u128::MAX {
                        view.rises.clone_from(&host.rises);
                        view.outputs.clear();
                        view.outputs.extend(host.outputs.iter().map(|w| w.0));
                    } else {
                        // Sparse sessions publish only the selected cells. The
                        // wire format carries holes for all remaining slots.
                        view.rises.resize(host.rises.len(), 0);
                        view.outputs.resize(host.outputs.len(), 0);
                        let mut bits = view.selection.0;
                        while bits != 0 {
                            let slot = bits.trailing_zeros() as usize;
                            bits &= bits - 1;
                            if let Some(word) = host.outputs.get(slot) {
                                view.outputs[slot] = word.0;
                                view.rises[slot] = host.rises[slot];
                            }
                        }
                    }
                    if view.debug_text != host.debug_text {
                        view.debug_text.clone_from(&host.debug_text);
                    }
                    let lost = host.move_events(&mut view.events, snapshot::EVENTS);
                    view.lost = view.lost.saturating_add(lost);
                } else if was_ready {
                    view.sleep(index, capture);
                }
            }
            st.qlost = s.handle.map_or(0, |h| self.kernel.bus().lost(h));
            view.stats = st;
        }
        match &mut snap.cycle {
            Some(c) => c.clone_from(&self.cycle),
            None => snap.cycle = Some(self.cycle.clone()),
        }
    }

    /// The parts of the snapshot that change only when modules start or go.
    fn rebuild(&self, snap: &mut snapshot::Snapshot) {
        snap.capture.clear();
        snap.modules = self
            .slots
            .iter()
            .map(|s| {
                let module = s.handle.and_then(|h| self.kernel.get(h));
                let (len, crc, stored) = self.storage.area(s.at).map_or((0, 0, "-"), |a| {
                    (a.meta.len, a.meta.crc, a.meta.mode.as_str())
                });
                let mode = module.map_or(stored, |m| m.mode().as_str());
                let mut view =
                    snapshot::ModuleView::new(s.name.clone(), module.is_some(), len, crc, mode);
                view.mask_supported = module.is_some_and(|m| m.supports_watch_mask());
                if let Some(old) = snap.modules.iter().find(|v| v.name == s.name) {
                    view.inherit(old);
                }
                view
            })
            .collect();
        snap.areas = self
            .storage
            .areas()
            .map(|(at, a)| snapshot::AreaView {
                name: a.meta.name.clone(),
                at: self.storage.diagnostic_offset(at),
                len: a.meta.len,
                gen: a.gen,
                mode: a.meta.mode.as_str(),
                memory: a.meta.memory,
                allow: a.meta.allow.clone(),
            })
            .collect();
        snap.storage = (
            self.storage.free(),
            self.storage.capacity(),
            self.storage.largest(),
        );
        snap.bad_boots = self.bad_boots;
        snap.layout = self.layout;
    }

    #[inline(never)]
    #[cfg_attr(feature = "transient4-control", optimize(speed))]
    fn run(&mut self) -> ! {
        let (mut ticker, error) = tick::Ticker::new(self.cycle.period_ms());
        if let Some(e) = error {
            self.log(
                "cycle",
                &format!("{e}; период по тикам FreeRTOS, сторож шага не работает"),
            );
        }
        watchdog::set_period(self.cycle.period_ms());
        loop {
            ticker.wait();
            watchdog::feed();
            let start = tick::now_us();
            let dt = self.cycle.begin(start);
            self.scan(dt);
            let end = tick::now_us();
            let overran = self.cycle.end(end);
            #[cfg(feature = "scan-profile")]
            let publishing = tick::now_us();
            self.publish();
            #[cfg(feature = "scan-profile")]
            let publish_us = tick::now_us().saturating_sub(publishing) as u32;
            if !self.quiesced && reboot::due() {
                self.reboot();
            }
            if overran {
                // As a PLC: a step that ran over waits for the next mark of the grid, the marks
                // passed during it are dropped. The wait also lets the idle task of the core run.
                ticker.skip();
            }
            let busy = tick::now_us();
            #[cfg(feature = "transient4-control")]
            self.admit_live_ota();
            self.between_steps();
            let between_us = tick::now_us().saturating_sub(busy).min(u32::MAX as u64) as u32;
            self.cycle.between(between_us);
            #[cfg(feature = "scan-profile")]
            if let Some(mut window) = io::PROFILE.try_lock() {
                let mut data = [
                    0,
                    0,
                    0,
                    end.saturating_sub(start) as u32,
                    publish_us,
                    between_us,
                ];
                let mut step = None;
                if let [s] = self.slots.as_slice() {
                    if !s.paused && !s.restart.waiting() {
                        if let Some(m) = s.handle.and_then(|h| self.kernel.get(h)) {
                            step = Some(s.steps);
                            data[0] = s.last_us;
                            (data[1], data[2]) = m.step_profile();
                        }
                    }
                }
                window.record(start, self.layout, step, data);
            }
            let want = self.wanted_period();
            if want != self.cycle.period_ms() {
                self.cycle.set_period(want);
                ticker.set_period(want);
                watchdog::set_period(want);
            }
        }
    }
}

/// Starts a background thread of the master (network, Modbus, expanders, the port, I²C writes).
/// On the dual-core ESP32 it runs on core 0: between steps a thread on the scan core would run its
/// code from flash there and push the code of the sheets out of that core's cache (a step with
/// Wi-Fi and MQTT on was 2.5× longer). `name` ends with a NUL.
pub(crate) fn spawn_background<F>(name: &'static [u8], stack: usize, f: F) -> bool
where
    F: FnOnce() + Send + 'static,
{
    #[cfg(target_arch = "xtensa")]
    let saved = {
        use esp_idf_svc::hal::{cpu::Core, task::thread::ThreadSpawnConfiguration};
        let saved = ThreadSpawnConfiguration::get();
        let conf = ThreadSpawnConfiguration {
            name: Some(name),
            pin_to_core: Some(Core::Core0),
            ..Default::default()
        };
        let _ = conf.set();
        saved
    };
    let label = core::str::from_utf8(name.strip_suffix(b"\0").unwrap_or(name)).unwrap_or("crab");
    let spawned = std::thread::Builder::new()
        .name(label.into())
        .stack_size(stack)
        .spawn(f);
    #[cfg(target_arch = "xtensa")]
    {
        // Back to what the calling thread had (none: the defaults).
        let _ = saved.unwrap_or_default().set();
    }
    spawned.is_ok()
}

pub fn main() {
    #[cfg(feature = "transient4-control")]
    {
        sys::link_patches();
        if ota_boot::selected() {
            ota_boot::run();
            return;
        }
    }
    run_runtime(Box::new(Master::new), true);
}

/// Retain the standard runtime code in isolated hardware test images
/// without linking a second, unused provisioned boot implementation.
#[cfg(feature = "transient4-runtime-test")]
pub(crate) fn run_legacy_runtime() {
    run_runtime(Box::new(Master::new), true);
}

/// The authenticated transient provider (after verifying the physical
/// table, signed completion and boot floor) supplies its lease on the
/// actual scan thread. This is the same normal runtime, network services,
/// scheduler and module startup as legacy, not the finite hardware probe.
/// No fallback to legacy mounting is allowed if authorization fails.
///
/// # Safety
/// Provider must establish the same exclusive live authority as
/// `BoardStorage::open_leased`, retain it until revoke, and never call this
/// entry from an incomplete transaction or a probe-only image.
#[cfg(feature = "transient4-storage")]
#[allow(dead_code)] // called only by a real provisioned provider
pub(crate) unsafe fn run_verified_runtime(
    authorize: impl FnOnce() -> Result<
            (
                crab_master_rs::storage::extents::Stamp,
                Box<dyn crab_master_rs::storage::extents::Authority>,
            ),
            String,
        > + Send
        + 'static,
) {
    run_runtime(
        Box::new(move || {
            let (stamp, authority) = authorize()?;
            let storage = unsafe { BoardStorage::open_leased(stamp, authority)? };
            Master::new_with_storage(Wamr::new()?, storage)
        }),
        true,
    );
}

/// Production-capable entry for an explicitly configured authenticated
/// management worker. Authorization and actual storage lease remain on
/// the scan thread; the worker's bounded channel only accepts verified
/// one-shot offers. This entry is never selected by default legacy main.
/// # Safety
/// Same physical/receipt/lock invariants as run_verified_runtime. The
/// provider must return the actual durable anchor for the verified stamp.
#[cfg(feature = "transient4-control")]
#[allow(dead_code)]
pub(crate) unsafe fn run_controlled_runtime(
    authorize: impl FnOnce() -> Result<
            (
                crab_master_rs::storage::extents::Stamp,
                crab_update::recovery_journal::Anchor,
                Box<dyn crab_master_rs::storage::extents::Authority>,
                Box<dyn FnOnce() + Send>,
            ),
            String,
        > + Send
        + 'static,
    receiver: ota_admission::ReceiverGate,
    network_services: bool,
) {
    run_runtime(
        Box::new(move || {
            let (stamp, anchor, authority, worker) = authorize()?;
            if !matches!(anchor,crab_update::recovery_journal::Anchor::Committed{generation,revision,..} if generation==stamp.generation&&revision==stamp.revision)
            {
                return Err("verified lease/anchor mismatch".into());
            }
            let storage = unsafe { BoardStorage::open_leased(stamp, authority)? };
            let mut master = Master::new_with_storage(Wamr::new()?, storage)?;
            master.ota = Some(ota_admission::Runtime {
                anchor,
                boot_id: stamp.boot_id,
                receiver,
            });
            use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
            let saved = ThreadSpawnConfiguration::get();
            ThreadSpawnConfiguration {
                name: Some(b"crab-ota\0"),
                priority: 4,
                ..Default::default()
            }
            .set()
            .map_err(|e| format!("OTA task: {e}"))?;
            let spawned = std::thread::Builder::new()
                .stack_size(48 * 1024)
                .spawn(worker);
            let _ = saved.unwrap_or_default().set();
            if spawned.is_err() {
                println!("err ota worker start");
            }
            Ok(master)
        }),
        network_services,
    );
}

/// Explicit hardware test: standard scan, module startup and USB I/O,
/// without network command/discovery startup (which reads the user's NVS).
/// Synthetic modules have no network/physical permissions. Never enabled
/// by the production provider.
#[cfg(feature = "transient4-runtime-test")]
#[allow(dead_code)]
pub(crate) unsafe fn run_verified_usb_test(
    authorize: impl FnOnce() -> Result<
            (
                crab_master_rs::storage::extents::Stamp,
                Box<dyn crab_master_rs::storage::extents::Authority>,
            ),
            String,
        > + Send
        + 'static,
) {
    run_runtime(
        Box::new(move || {
            let (stamp, authority) = authorize()?;
            let storage = unsafe { BoardStorage::open_leased(stamp, authority)? };
            Master::new_with_storage(Wamr::new()?, storage)
        }),
        false,
    );
}

#[cfg_attr(feature = "transient4-control", optimize(size))]
fn run_runtime(
    start: Box<dyn FnOnce() -> Result<Master, String> + Send + 'static>,
    network_services: bool,
) {
    sys::link_patches();
    // On the dual-core ESP32 the sheets run on the APP core, away from Wi-Fi, lwIP and the
    // Ethernet driver on core 0 (a bench showed a 3.6× longer step with Wi-Fi and MQTT on).
    // The scan runs at a high priority on both chips (`specs/fast-cycle`).
    {
        use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
        let conf = ThreadSpawnConfiguration {
            name: Some(b"crab-runtime\0"),
            #[cfg(target_arch = "xtensa")]
            pin_to_core: Some(esp_idf_svc::hal::cpu::Core::Core1),
            priority: SCAN_PRIORITY,
            ..Default::default()
        };
        if let Err(e) = conf.set() {
            println!("warn runtime thread: {e}");
        }
    }
    let runtime = std::thread::Builder::new()
        .stack_size(RUNTIME_STACK)
        .spawn(move || {
            let started = usb::init().and_then(|()| {
                coredump::init();
                start()
            });
            match started {
                Ok(mut master) => {
                    println!("master ready");
                    if !io::start() {
                        println!("err io thread");
                    }
                    if network_services {
                        if !netcmd::start() {
                            println!("err netcmd thread");
                        }
                        if !netfind::start() {
                            println!("err netfind thread");
                        }
                    }
                    master.run()
                }
                Err(e) => println!("err {e}"),
            }
        })
        .expect("runtime thread");
    let _ = runtime.join();
}
