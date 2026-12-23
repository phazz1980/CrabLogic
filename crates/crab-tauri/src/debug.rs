//! Online debugging in the Tauri shell (`specs/tauri-debug`): the board runs the master firmware,
//! a session thread (`crab_debug::MasterSession`) keeps the values, and a relay thread sends the
//! frame as `debug` events when it changed. Same rules as the egui editor
//! (`crab-editor/src/debugview.rs`): the session is exclusive with the simulation, the port monitor,
//! uploads and flashing.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crab_build::{net_link::BoardLink, Chosen};
use crab_codegen::Program;
use crab_core::{Library, LocalValues, Project, SignalType};
use crab_debug::{Command, Connector, DebugTable, Live, MasterSession, Source, Value};
use serde::Serialize;
use serde_json::{json, Value as Json};
use tauri::{AppHandle, Emitter, Manager};

use crab_app::state::EditLock;

pub mod params;
pub mod plots;
pub(crate) mod web_panel;

static NEXT_TUNE_SESSION: AtomicU32 = AtomicU32::new(1);

/// Name of the Tauri event with the debug frame.
pub const DEBUG_EVENT: &str = "debug";
/// How often the relay looks at the session: frames go out only when they changed.
const FRAME_EVERY: Duration = Duration::from_millis(100);
/// Playback delay for buffered signal history, matching `crab-editor` (`SHOW_DELAY`).
const SHOW_DELAY_MS: f64 = 350.0;

/// The port monitor shows the console of the debug session instead of opening the port (a COM port
/// has one owner): set while the monitor tab is attached to a running session.
static CONSOLE_ATTACHED: AtomicBool = AtomicBool::new(false);

/// Whether a debug session is running.
pub fn is_active(app: &AppHandle) -> bool {
    app.state::<DebugSlot>()
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
}

/// Attaches the monitor to the console of the running session, or detaches it.
pub fn attach_console(on: bool) {
    CONSOLE_ATTACHED.store(on, Ordering::Release);
}

/// Whether the monitor shows the console of the session.
pub fn console_attached() -> bool {
    CONSOLE_ATTACHED.load(Ordering::Acquire)
}

/// Starts counting the maxima on the board anew (`ResetStats`).
pub fn reset_stats(app: &AppHandle) -> Result<(), String> {
    let slot = app.state::<DebugSlot>();
    let guard = slot
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let running = guard.as_ref().ok_or("отладка не подключена")?;
    running.session.send(Command::ResetStats);
    Ok(())
}

/// Returns the incremental board diagnostic records without opening another port.
pub fn diagnostic_journal(app: &AppHandle, open: bool) -> Result<Vec<String>, String> {
    let slot = app.state::<DebugSlot>();
    let guard = slot
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.as_ref() {
        Some(running) => running.session.diagnostic_journal(open),
        None if !open => Ok(Vec::new()),
        None => Err("Подключите отладку платы".into()),
    }
}

/// Sends typed bytes (line ending included) to the console of the running session.
pub fn console_input(app: &AppHandle, bytes: Vec<u8>) -> Result<(), String> {
    let slot = app.state::<DebugSlot>();
    let guard = slot
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let running = guard.as_ref().ok_or("отладка не подключена")?;
    running.session.send(Command::TextIn(bytes));
    Ok(())
}
/// How many `FRAME_EVERY` steps `connect` waits for the board to say whether its modules match.
const VERDICT_TRIES: u32 = 50;

/// One output of the debug table as the front end knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// Entry of the debug table.
    index: usize,
    /// `"block.port"`.
    key: String,
    ty: SignalType,
    /// Entry of the variable a variable block reads: a hand-set value goes there, not onto the output.
    var: Option<usize>,
    /// Entry of `table.texts` / `live.texts` when the value is a string (not in `entries`).
    text: Option<usize>,
}

/// Value of an output and whether it is forced by hand.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DebugPort {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hz: Option<u32>,
    pub integer: bool,
    pub value: Json,
    pub forced: bool,
}

/// One timestamped signal sample for buffered playback on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DebugSample {
    /// Milliseconds since session start (`live.clock`).
    pub t: f64,
    /// `bool` for events, number for `int`/`float` samples.
    pub v: Json,
}

/// Fresh history points since the previous relayed frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DebugTimeline {
    /// Current session time in milliseconds (`live.clock.elapsed()`).
    pub now_ms: f64,
    /// How far behind `now_ms` the front end plays buffered samples.
    pub delay_ms: f64,
    /// New samples keyed by `"block.port"`.
    pub samples: BTreeMap<String, Vec<DebugSample>>,
}

/// Payload of a `debug` event (also returned by `debug_connect`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DebugFrame {
    pub connected: bool,
    /// Connected to firmware that runs this schema.
    pub online: bool,
    pub status: String,
    pub needs_password: bool,
    /// Connected, but the modules on the board differ from the schema: the editor uploads them.
    pub stale: bool,
    pub firmware_mismatch: Option<FirmwareMismatch>,
    pub safe_mode: Option<SafeModeInfo>,
    pub text_debug_unavailable: bool,
    /// The cycle and memory figures of the board (the diagnostics window); none while it has not told.
    pub diag: Option<crate::diag::DiagInfo>,
    /// Inputs, variables and array elements with live values (the «Значения» window).
    pub values: Vec<crate::watch::DebugValue>,
    /// String variables.
    pub texts: Vec<crate::watch::DebugText>,
    /// Forced entries of the debug table (outputs, variables and array elements).
    pub forced: u32,
    /// Network address of the board once it has one (the status bar shows it as a link).
    pub address: Option<String>,
    /// Outputs by `"block.port"`.
    pub ports: BTreeMap<String, DebugPort>,
    /// Fresh timestamped samples for smooth buffered playback on the canvas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<DebugTimeline>,
}

/// Installed and bundled master versions for the selected board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirmwareMismatch {
    pub board: String,
    pub bundled: String,
}

/// Safe mode reported by the master after repeated crashes/watchdog trips.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SafeModeInfo {
    pub bad_boots: u32,
    pub trip: Option<String>,
}

fn firmware_mismatch(master_id: Option<&str>, bundled: Option<&str>) -> Option<FirmwareMismatch> {
    let board = master_id?.strip_prefix(crab_build::flash::RUST_ID_PREFIX)?;
    let bundled = bundled?;
    (board != bundled && !board.is_empty() && !bundled.is_empty()).then(|| FirmwareMismatch {
        board: board.to_owned(),
        bundled: bundled.to_owned(),
    })
}

/// A running session with its relay thread.
struct Running {
    web_panel: Option<web_panel::UsbPanel>,
    plots: Mutex<Vec<String>>,
    visible: Mutex<Vec<String>>,
    capture: Arc<Mutex<(Vec<usize>, Vec<usize>)>>,
    session: Arc<MasterSession>,
    outputs: Vec<Output>,
    watch: crate::watch::Watch,
    tuning: Vec<crab_build::debug_link::TuneModule>,
    tune_id: u32,
    stop: Arc<AtomicBool>,
    relay: Option<JoinHandle<()>>,
}

/// The debug session, if any.
#[derive(Default)]
pub struct DebugSlot(Mutex<Option<Running>>, Mutex<web_panel::Access>);

/// The outputs of the table, in table order.
fn watched_outputs(table: &DebugTable) -> Vec<Output> {
    table
        .entries
        .iter()
        .enumerate()
        .filter_map(|(index, e)| match &e.source {
            Source::Output(port) => Some(Output {
                index,
                key: port.to_string(),
                ty: e.ty,
                var: None,
                text: None,
            }),
            _ => None,
        })
        .chain(
            table
                .texts
                .iter()
                .enumerate()
                .filter_map(|(i, t)| match &t.source {
                    Source::Output(port) => Some(Output {
                        index: usize::MAX,
                        key: port.to_string(),
                        ty: SignalType::Int,
                        var: None,
                        text: Some(i),
                    }),
                    _ => None,
                }),
        )
        .collect()
}

/// Points the outputs of variable blocks at the variable's entry of the table.
fn bind_vars(outputs: &mut [Output], project: &Project, table: &DebugTable) {
    for o in outputs {
        let block = o.key.split('.').next().unwrap_or_default();
        o.var = project
            .logic
            .blocks
            .iter()
            .find(|b| b.id == block)
            .and_then(|b| b.var_name())
            .and_then(|name| table.var_index(name));
        // A string variable has no entry of numbers: its block shows the text of the variable.
        if o.var.is_none() && o.text.is_none() {
            o.text = project
                .logic
                .blocks
                .iter()
                .find(|b| b.id == block)
                .and_then(|b| b.var_name())
                .and_then(|name| {
                    table
                        .texts
                        .iter()
                        .position(|t| matches!(&t.source, Source::Var(v) if v == name))
                })
                .or(o.text);
        }
    }
}

/// The frame of the session: what the board reports now.
fn frame_of(live: &Live, outputs: &[Output]) -> DebugFrame {
    let version = live
        .master_id
        .as_deref()
        .filter(|_| live.connected && !live.needs_password)
        .and_then(|id| id.strip_prefix(crab_build::flash::RUST_ID_PREFIX))
        .filter(|v| !v.is_empty());
    let baud_rate = live
        .baud_rate
        .filter(|_| live.connected && !live.needs_password);
    DebugFrame {
        connected: live.connected,
        online: live.connected && live.schema_matches == Some(true),
        status: live.status.clone(),
        needs_password: live.needs_password,
        stale: live.connected && live.schema_matches == Some(false),
        firmware_mismatch: None,
        safe_mode: live
            .master_safe
            .filter(|_| live.connected)
            .map(|bad_boots| SafeModeInfo {
                bad_boots,
                trip: live.master_trip.clone(),
            }),
        text_debug_unavailable: live.connected
            && live.text_watch == Some(false)
            && !live.texts.is_empty(),
        diag: crate::diag::report_with_reset(
            live.stats
                .as_ref()
                .filter(|_| live.connected && live.schema_matches == Some(true)),
            live.uptime_ms
                .filter(|_| live.connected && !live.needs_password),
            live.master_reset
                .as_deref()
                .filter(|_| live.connected && !live.needs_password),
            live.master_bad_boots
                .filter(|_| live.connected && !live.needs_password),
            live.master_trip
                .as_deref()
                .filter(|_| live.connected && !live.needs_password),
        )
        .or_else(|| (version.is_some() || baud_rate.is_some()).then(crate::diag::DiagInfo::default))
        .map(|mut info| {
            info.master_version = version.map(str::to_owned);
            info.baud_rate = baud_rate;
            info
        }),
        values: Vec::new(),
        texts: Vec::new(),
        forced: live.forced.iter().flatten().count() as u32,
        address: live.address.clone().filter(|_| live.connected),
        ports: outputs
            .iter()
            .map(|o| {
                if let Some(text) = o.text {
                    let value = live
                        .texts
                        .get(text)
                        .cloned()
                        .flatten()
                        .map_or(Json::Null, Json::String);
                    return (
                        o.key.clone(),
                        DebugPort {
                            hz: None,
                            integer: false,
                            value,
                            forced: false,
                        },
                    );
                }
                let port = DebugPort {
                    hz: if live
                        .forced
                        .get(o.var.unwrap_or(o.index))
                        .is_some_and(Option::is_some)
                    {
                        None
                    } else {
                        live.rate_hz.get(&o.index).copied()
                    },
                    integer: o.ty == SignalType::Int,
                    value: live
                        .values
                        .get(o.index)
                        .copied()
                        .flatten()
                        .map_or(Json::Null, json_of),
                    forced: live
                        .forced
                        .get(o.var.unwrap_or(o.index))
                        .is_some_and(Option::is_some),
                };
                (o.key.clone(), port)
            })
            .collect(),
        timeline: None,
    }
}

/// Cursor tracking the last history timestamp sent for each output during one connection epoch.
struct TimelineCursor {
    epoch: u64,
    last_t_ms: Vec<f64>,
}

impl TimelineCursor {
    fn new(len: usize) -> Self {
        Self {
            epoch: u64::MAX,
            last_t_ms: vec![f64::NEG_INFINITY; len],
        }
    }

    fn reset(&mut self, epoch: u64, len: usize) {
        self.epoch = epoch;
        self.last_t_ms.clear();
        self.last_t_ms.resize(len, f64::NEG_INFINITY);
    }
}

/// Max new samples attached per port in a single relayed frame.
const MAX_SAMPLES_PER_PORT: usize = 64;

/// Collects history samples newer than `cursor` for smooth buffered playback on the canvas.
fn collect_timeline(
    live: &Live,
    outputs: &[Output],
    now_ms: f64,
    cursor: &mut TimelineCursor,
) -> Option<DebugTimeline> {
    if !live.connected || live.schema_matches != Some(true) {
        return None;
    }
    if cursor.epoch != live.tune_epoch || cursor.last_t_ms.len() != outputs.len() {
        cursor.reset(live.tune_epoch, outputs.len());
    }
    let mut samples = BTreeMap::new();
    for (slot, o) in outputs.iter().enumerate() {
        if o.text.is_some() {
            continue;
        }
        if live
            .forced
            .get(o.var.unwrap_or(o.index))
            .is_some_and(Option::is_some)
        {
            continue;
        }
        if o.ty == SignalType::Bool && !live.events {
            continue;
        }
        let Some(h) = live.history.get(o.index) else {
            continue;
        };
        let last = cursor.last_t_ms[slot];
        let start = h.partition_point(|(t, _)| *t * 1000.0 <= last);
        if start >= h.len() {
            continue;
        }
        let slice = &h[start..];
        let trim = slice.len().saturating_sub(MAX_SAMPLES_PER_PORT);
        let mut pts = Vec::with_capacity(slice.len() - trim);
        let mut newest = last;
        for &(t_s, y) in &slice[trim..] {
            let t_ms = t_s * 1000.0;
            if !t_ms.is_finite() || !y.is_finite() {
                continue;
            }
            let v = match o.ty {
                SignalType::Bool => json!(y != 0.0),
                SignalType::Int => json!(y.round() as i32),
                _ => match serde_json::Number::from_f64(y) {
                    Some(n) => Json::Number(n),
                    None => continue,
                },
            };
            newest = t_ms;
            pts.push(DebugSample { t: t_ms, v });
        }
        if !pts.is_empty() {
            cursor.last_t_ms[slot] = newest;
            samples.insert(o.key.clone(), pts);
        }
    }
    (!samples.is_empty()).then_some(DebugTimeline {
        now_ms,
        delay_ms: SHOW_DELAY_MS,
        samples,
    })
}

/// The frame after a disconnect: nothing is connected, nothing is forced.
fn off_frame() -> DebugFrame {
    DebugFrame {
        connected: false,
        online: false,
        status: "Отключено".to_owned(),
        needs_password: false,
        stale: false,
        firmware_mismatch: None,
        safe_mode: None,
        text_debug_unavailable: false,
        diag: None,
        values: Vec::new(),
        texts: Vec::new(),
        forced: 0,
        address: None,
        ports: BTreeMap::new(),
        timeline: None,
    }
}

/// Status line of the monitor attached to the console of the debug session.
pub const CONSOLE_STATUS: &str = "Консоль отладки (порт занят отладкой)";

/// A board value as JSON; NaN and infinity have no JSON form and become `null`.
fn json_of(v: Value) -> Json {
    match v {
        Value::Bool(b) => json!(b),
        Value::Int(i) => json!(i),
        Value::Float(f) => {
            serde_json::Number::from_f64(f64::from(f)).map_or(Json::Null, Json::Number)
        }
    }
}

/// A value from the front end, cast to the type of the output.
fn value_of(ty: SignalType, v: &Json) -> Result<Value, String> {
    match ty {
        SignalType::Bool => match v {
            Json::Bool(b) => Ok(Value::Bool(*b)),
            _ => Err("для выхода да/нет нужно значение true или false".to_owned()),
        },
        _ => {
            let x = v
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| "нужно число".to_owned())?;
            Ok(if ty == SignalType::Int {
                Value::Int(x.round() as i32)
            } else {
                Value::Float(x as f32)
            })
        }
    }
}

/// Relay thread: sends the frame when it differs from the last one sent, until stopped.
fn relay_frames(
    app: AppHandle,
    session: Weak<MasterSession>,
    outputs: Vec<Output>,
    watch: crate::watch::Watch,
    stop: Arc<AtomicBool>,
    bundled: Option<String>,
    capture: Arc<Mutex<(Vec<usize>, Vec<usize>)>>,
) {
    let mut sent = None;
    let mut prev: Option<DebugFrame> = None;
    let mut cursor = TimelineCursor::new(outputs.len());
    let mut seen = 0;
    while !stop.load(Ordering::Acquire) {
        thread::sleep(FRAME_EVERY);
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Some(session) = session.upgrade() else {
            break;
        };
        let live = session.snapshot();
        if live.connected && live.scope && live.schema_matches == Some(true) {
            let desired = capture.lock().unwrap_or_else(|e| e.into_inner());
            let state = (live.tune_epoch, live.scope_mask, desired.clone());
            if sent.as_ref() != Some(&state) {
                session.send(Command::Visible {
                    precise: desired.0.clone(),
                    rate: desired.1.clone(),
                });
                sent = Some(state);
            }
        } else {
            sent = None;
        }
        drop(session);
        let mut next = frame_of(&live, &outputs);
        if live.connected {
            next.firmware_mismatch =
                firmware_mismatch(live.master_id.as_deref(), bundled.as_deref());
        }
        (next.values, next.texts) = crate::watch::values_of(&live, &watch);
        // With the new scope protocol the canvas shows the latest values and average
        // frequency. Detailed timestamps are read only by the separate plot window.
        if live.events {
            if let Some(clock) = live.clock {
                let now_ms = clock.elapsed().as_secs_f64() * 1000.0;
                next.timeline = collect_timeline(&live, &outputs, now_ms, &mut cursor);
            }
        }
        // Lines are counted always, so the monitor attached later starts from the present.
        let fresh: Vec<String> = live.console_after(seen).to_vec();
        seen = live.console_total;
        if !fresh.is_empty() && console_attached() {
            let _ = app.emit(
                crate::monitor::MONITOR_EVENT,
                crate::monitor::MonitorEvent {
                    connected: true,
                    status: CONSOLE_STATUS.to_owned(),
                    lines: fresh,
                    note: None,
                },
            );
        }
        let has_samples = next.timeline.is_some();
        let mut comparable = next.clone();
        comparable.timeline = None;
        if has_samples || prev.as_ref() != Some(&comparable) {
            let _ = app.emit(DEBUG_EVENT, &next);
            prev = Some(comparable);
        }
    }
}

/// Stops a session: releases the forced values, stops the threads, tells the front end.
fn shutdown(app: &AppHandle, mut running: Running) {
    running.session.disable_tuning();
    running.session.send(Command::ReleaseAll);
    running.stop.store(true, Ordering::Release);
    if let Some(handle) = running.relay.take() {
        let _ = handle.join();
    }
    match Arc::try_unwrap(running.session) {
        Ok(session) => session.stop(),
        Err(session) => session.send(Command::Stop),
    }
    let _ = app.emit(DEBUG_EVENT, &off_frame());
    if CONSOLE_ATTACHED.swap(false, Ordering::AcqRel) {
        let _ = app.emit(
            crate::monitor::MONITOR_EVENT,
            crate::monitor::MonitorEvent {
                connected: false,
                status: "Отладка отключена".to_owned(),
                lines: Vec::new(),
                note: Some("консоль отладки закрыта: отладка отключена".to_owned()),
            },
        );
    }
}

/// Drops the debug session, if any. Called before anything else takes the board (upload, flash,
/// monitor, simulation); blocks for the time the session thread needs to stop.
pub fn stop_session(app: &AppHandle) {
    let slot = app.state::<DebugSlot>();
    let taken = {
        let mut guard = slot
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Close tuning before this session ceases to be current. A dialog command
        // holding a cloned Arc cannot write after a replacement session takes over.
        if let Some(running) = guard.as_ref() {
            running.session.disable_tuning();
        }
        guard.take()
    };
    if let Some(running) = taken {
        shutdown(app, running);
    }
    // The schema is editable again: this is the only place that clears the debug lock.
    app.state::<Arc<EditLock>>().set_debug(false);
}

/// Connector of the link: USB, or the network with the project password.
fn connector(project: &Project, chosen: &Chosen) -> Result<Connector, String> {
    match chosen {
        Chosen::Serial(port) => Ok(crab_debug::transport::serial(port)),
        Chosen::Net(host) => {
            // An open board takes an empty password; a keyed one answers NoPassword at login.
            let password = &project.config.project.password;
            Ok(crab_debug::transport::tcp(host, password))
        }
    }
}

/// Connects to the board running the modules of `project`, on `link` (`COM5`, `tcp:host`) or on the
/// link of the project when `None`. Builds the modules first, so it blocks: call it off the UI
/// thread. The simulation, the monitor and the old session let go first.
pub fn connect(
    app: &AppHandle,
    project: Project,
    lib: Library,
    link: Option<String>,
) -> Result<DebugFrame, String> {
    stop_session(app);
    crate::stop_sim(app)?;
    // Locked from the start: the modules are built from this copy of the project.
    let lock = app.state::<Arc<EditLock>>();
    lock.set_debug(true);
    let result = connect_session(app, project, lib, link);
    if result.is_err() {
        lock.set_debug(false);
    }
    result
}

fn connect_session(
    app: &AppHandle,
    project: Project,
    lib: Library,
    link: Option<String>,
) -> Result<DebugFrame, String> {
    app.state::<crate::monitor::MonitorSlot>().release(app);

    let chosen = match link {
        Some(text) => match BoardLink::parse(&text) {
            BoardLink::Serial(port) => Chosen::Serial(port),
            BoardLink::Tcp(host) => Chosen::Net(host),
        },
        None => crab_build::project_link(&project.config.board)?,
    };
    // The same project the upload built (local values included), or the CRCs differ.
    let store = LocalValues::open_default().map_err(|e| e.to_string())?;
    let project = project.with_local(&lib, &store);
    let connector = connector(&project, &chosen)?;

    let prepared = crab_codegen::prepare(&project, &lib);
    let mut program = Program::build(&prepared, &lib).map_err(|e| e.to_string())?;
    program
        .auto_group_for_board(true)
        .map_err(|e| e.to_string())?;
    let table = crab_codegen::debug::debug_table(&program);
    let (modules, tuning) =
        crab_build::debug_link::debug_modules_with_tuning(&program, &table, &prepared.work_dir())?;

    let mut outputs = watched_outputs(&table);
    bind_vars(&mut outputs, &project, &table);
    let watch =
        crate::watch::watch_of(&table, &crate::watch::input_indexes(&project, &lib, &table));
    let session = Arc::new(MasterSession::start(table, modules, connector, || {}));
    // The board names its modules in the first moments: wait for the verdict (match or not), so
    // the editor can upload at once instead of showing a board that runs another schema.
    let mut live = session.snapshot();
    for _ in 0..VERDICT_TRIES {
        if (live.schema_matches.is_some() && !live.modcaps.is_empty()) || live.needs_password {
            break;
        }
        thread::sleep(FRAME_EVERY);
        live = session.snapshot();
    }
    // The link never came up (a closed socket, a wrong address): say so, not a dead "connected" state.
    if !live.connected && !live.needs_password {
        let status = live.status.clone();
        drop(session);
        return Err(status);
    }
    // A board with the master of another chip: nothing to debug, and the editor must not upload to it.
    if let Some(message) =
        crab_core::pins::master_chip_mismatch(&project.config.board, &live.modcaps)
    {
        drop(session);
        return Err(message);
    }
    let bundled = crab_build::flash::firmware_dir()
        .and_then(|dir| crab_build::flash::find_image(&dir, &project.config.board.fqbn).ok())
        .map(|image| image.info.version);
    let mut first = frame_of(&live, &outputs);
    if live.connected {
        first.firmware_mismatch = firmware_mismatch(live.master_id.as_deref(), bundled.as_deref());
    }
    (first.values, first.texts) = crate::watch::values_of(&live, &watch);

    let stop = Arc::new(AtomicBool::new(false));
    let capture = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    let relay = {
        let capture = capture.clone();
        let (app, weak, outputs, watch, stop) = (
            app.clone(),
            Arc::downgrade(&session),
            outputs.clone(),
            watch.clone(),
            stop.clone(),
        );
        thread::spawn(move || relay_frames(app, weak, outputs, watch, stop, bundled, capture))
    };
    let slot = app.state::<DebugSlot>();
    let web_panel = web_panel::UsbPanel::new(&chosen, &prepared.logic, &outputs, |id| {
        prepared.layout.blocks.contains_key(id)
    });
    let identity = web_panel
        .as_ref()
        .and_then(|panel| panel.identity(&project));
    let mut guard = slot
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    slot.1
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind(identity);
    *guard = Some(Running {
        web_panel,
        plots: Mutex::default(),
        visible: Mutex::default(),
        capture,
        session,
        outputs,
        watch,
        tuning,
        tune_id: NEXT_TUNE_SESSION.fetch_add(1, Ordering::Relaxed),
        stop,
        relay: Some(relay),
    });
    drop(guard);
    // Set again: a stop that came while the modules were built cleared the lock.
    app.state::<Arc<EditLock>>().set_debug(true);
    Ok(first)
}

/// Runs `f` on the running session; an error when it is not connected.
fn with_running<T>(
    app: &AppHandle,
    f: impl FnOnce(&Running) -> Result<T, String>,
) -> Result<T, String> {
    let slot = app.state::<DebugSlot>();
    let guard = slot
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = match guard.as_ref() {
        Some(running) => f(running),
        None => Err("отладка не подключена".to_owned()),
    };
    result
}

/// Forces the output `port` (`"block.port"`) to `value`; `None` releases it.
pub fn force(app: &AppHandle, port: &str, value: Option<&Json>) -> Result<(), String> {
    with_running(app, |running| {
        let out = running
            .outputs
            .iter()
            .find(|o| o.key == port)
            .ok_or_else(|| format!("выхода {port} нет в отладке"))?;
        if out.text.is_some() {
            return Err("строку в отладке можно только смотреть".to_owned());
        }
        let value = value.map(|v| value_of(out.ty, v)).transpose()?;
        // A variable block forces the variable itself (a forced output would not change it); a
        // write would be overwritten by the logic on the next scan.
        running.session.send(Command::Force {
            index: out.var.unwrap_or(out.index),
            value,
        });
        Ok(())
    })
}

/// Writes (`set`, a variable once), forces (`force`) or releases (`release`) the row `index` of the
/// values window.
pub fn set_value(
    app: &AppHandle,
    index: u32,
    mode: &str,
    value: Option<&Json>,
) -> Result<(), String> {
    with_running(app, |running| {
        let row = running
            .watch
            .rows
            .iter()
            .find(|r| r.index == index as usize)
            .ok_or_else(|| format!("строки {index} нет в отладке"))?;
        let index = row.index;
        let typed = |value: Option<&Json>| {
            let v = value.ok_or_else(|| "нужно значение".to_owned())?;
            value_of(row.ty, v)
        };
        let command = match mode {
            "set" => {
                return Err(
                    "Разовая запись в отладке платы недоступна; используйте форсировку".to_owned(),
                )
            }
            "force" => Command::Force {
                index,
                value: Some(typed(value)?),
            },
            "release" => Command::Force { index, value: None },
            other => return Err(format!("неизвестное действие: {other}")),
        };
        running.session.send(command);
        Ok(())
    })
}

/// Releases the output `port`, or every forced value when `port` is `None`.
pub fn release(app: &AppHandle, port: Option<&str>) -> Result<(), String> {
    match port {
        Some(port) => force(app, port, None),
        None => with_running(app, |running| {
            running.session.send(Command::ReleaseAll);
            Ok(())
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_core::PortRef;
    use crab_debug::table::Entry;

    fn entry(source: Source, ty: SignalType) -> Entry {
        Entry {
            source,
            ty,
            storage: "s".to_owned(),
            cpp_type: "",
        }
    }

    fn test_live(configure: impl FnOnce(&mut Live)) -> Live {
        let mut live = Live::default();
        configure(&mut live);
        live
    }

    #[test]
    fn string_output_shows_its_text() {
        use crab_debug::table::TextEntry;
        let table = DebugTable {
            entries: Vec::new(),
            texts: vec![TextEntry {
                source: Source::Output(PortRef::new("name", "out")),
                storage: "s".to_owned(),
            }],
        };
        let outputs = watched_outputs(&table);
        assert_eq!(outputs.len(), 1);
        let live = test_live(|live| {
            live.connected = true;
            live.texts = vec![Some("abc".to_owned())];
        });
        assert_eq!(
            frame_of(&live, &outputs).ports["name.out"].value,
            json!("abc")
        );
    }

    #[test]
    fn diagnostics_show_only_the_connected_master_version() {
        let mut live = test_live(|live| {
            live.connected = true;
            live.master_id = Some("rs-2.5.9".into());
            live.baud_rate = Some(460_800);
        });
        let version = |live: &Live| frame_of(live, &[]).diag.and_then(|d| d.master_version);
        assert_eq!(version(&live).as_deref(), Some("2.5.9"));
        assert_eq!(frame_of(&live, &[]).diag.unwrap().baud_rate, Some(460_800));
        live.connected = false;
        assert_eq!(frame_of(&live, &[]).diag.and_then(|d| d.baud_rate), None);
        assert_eq!(version(&live), None);
        live.connected = true;
        live.master_id = Some("legacy".into());
        assert_eq!(version(&live), None);
    }

    #[test]
    fn warns_for_older_and_newer_but_not_equal_or_unknown_master() {
        for id in ["rs-2.5.2", "rs-2.5.4"] {
            let mismatch = firmware_mismatch(Some(id), Some("2.5.3")).unwrap();
            assert_eq!(mismatch.board, &id[3..]);
            assert_eq!(mismatch.bundled, "2.5.3");
        }
        assert!(firmware_mismatch(Some("rs-2.5.3"), Some("2.5.3")).is_none());
        assert!(firmware_mismatch(Some("legacy"), Some("2.5.3")).is_none());
        assert!(firmware_mismatch(Some("rs-2.5.2"), None).is_none());
    }

    #[test]
    fn frame_lists_outputs_by_port_name() {
        let table = DebugTable {
            entries: vec![
                entry(
                    Source::Output(PortRef::new("pump", "run")),
                    SignalType::Bool,
                ),
                entry(Source::Var("temp".into()), SignalType::Float),
                entry(
                    Source::Output(PortRef::new("tank", "level")),
                    SignalType::Float,
                ),
            ],
            texts: Vec::new(),
        };
        let outputs = watched_outputs(&table);
        assert_eq!(outputs.len(), 2);
        let live = test_live(|live| {
            live.connected = true;
            live.schema_matches = Some(true);
            live.status = "ok".to_owned();
            live.values = vec![Some(Value::Bool(true)), None, Some(Value::Float(f32::NAN))];
            live.forced = vec![None, None, Some(Value::Float(2.5))];
        });
        let frame = frame_of(&live, &outputs);
        assert!(frame.connected && frame.online);
        assert_eq!(frame.forced, 1);
        assert_eq!(
            frame.ports["pump.run"],
            DebugPort {
                hz: None,
                integer: false,
                value: json!(true),
                forced: false
            }
        );
        assert_eq!(
            frame.ports["tank.level"],
            DebugPort {
                hz: None,
                integer: false,
                value: Json::Null,
                forced: true
            }
        );
    }

    #[test]
    fn foreign_firmware_is_connected_but_not_online() {
        let live = test_live(|live| {
            live.connected = true;
            live.schema_matches = Some(false);
        });
        let frame = frame_of(&live, &[]);
        assert!(frame.connected);
        assert!(!frame.online);
        assert!(frame.stale);
    }

    #[test]
    fn matching_or_unknown_modules_are_not_stale() {
        for schema_matches in [Some(true), None] {
            let live = test_live(|live| {
                live.connected = true;
                live.schema_matches = schema_matches;
            });
            assert!(!frame_of(&live, &[]).stale);
        }
    }

    #[test]
    fn forced_value_follows_output_type() {
        assert_eq!(
            value_of(SignalType::Bool, &json!(true)),
            Ok(Value::Bool(true))
        );
        assert!(value_of(SignalType::Bool, &json!(1)).is_err());
        assert_eq!(value_of(SignalType::Int, &json!(2.6)), Ok(Value::Int(3)));
        assert_eq!(
            value_of(SignalType::Float, &json!(0.5)),
            Ok(Value::Float(0.5))
        );
        assert!(value_of(SignalType::Float, &json!("x")).is_err());
    }

    #[test]
    fn collect_timeline_sends_only_new_samples_and_skips_forced() {
        let outputs = vec![
            Output {
                index: 0,
                key: "b.q".to_owned(),
                ty: SignalType::Bool,
                var: None,
                text: None,
            },
            Output {
                index: 1,
                key: "c.n".to_owned(),
                ty: SignalType::Int,
                var: None,
                text: None,
            },
            Output {
                index: 2,
                key: "f.x".to_owned(),
                ty: SignalType::Float,
                var: None,
                text: None,
            },
        ];
        let mut cursor = TimelineCursor::new(outputs.len());
        let live = test_live(|live| {
            live.connected = true;
            live.schema_matches = Some(true);
            live.events = true;
            live.tune_epoch = 1;
            live.forced = vec![None, Some(Value::Int(9)), None];
            live.history = vec![
                vec![(0.6, 0.0), (0.7, 1.0)],
                vec![(0.6, 1.0), (0.8, 2.0)],
                vec![(0.6, 1.25), (0.8, f64::NAN), (0.9, 2.5)],
            ];
        });

        let tl = collect_timeline(&live, &outputs, 1000.0, &mut cursor).unwrap();
        assert_eq!(tl.delay_ms, SHOW_DELAY_MS);
        assert_eq!(tl.samples["b.q"].len(), 2);
        assert_eq!(tl.samples["b.q"][1].v, json!(true));
        // Forced port is bypassed.
        assert!(!tl.samples.contains_key("c.n"));
        // NaN is filtered out.
        assert_eq!(tl.samples["f.x"].len(), 2);
        assert_eq!(tl.samples["f.x"][1].v, json!(2.5));

        // Same history produces no redundant timeline.
        assert!(collect_timeline(&live, &outputs, 1100.0, &mut cursor).is_none());

        // A new epoch resets the cursor.
        let mut next_live = live.clone();
        next_live.tune_epoch = 2;
        assert!(collect_timeline(&next_live, &outputs, 1200.0, &mut cursor).is_some());
    }

    #[test]
    fn collect_timeline_skips_bool_without_events() {
        let outputs = vec![Output {
            index: 0,
            key: "b.q".to_owned(),
            ty: SignalType::Bool,
            var: None,
            text: None,
        }];
        let mut cursor = TimelineCursor::new(1);
        let live = test_live(|live| {
            live.connected = true;
            live.schema_matches = Some(true);
            live.events = false;
            live.history = vec![vec![(0.5, 1.0)]];
        });
        assert!(collect_timeline(&live, &outputs, 1000.0, &mut cursor).is_none());
    }
}
