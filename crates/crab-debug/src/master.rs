//! Debugging through the master firmware (`specs/wasm-only`): the host polls the values
//! of every watched signal of each module with `out <module> <n>` and shows them like
//! the binary session does. The board keeps running its modules; nothing is flashed.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crab_core::SignalType;

use crate::protocol::{MasterMemory, ModuleMemory, NvsStats, SheetStats, Stats};
use crate::table::{DebugTable, Value};
use crate::transport::{Connector, Transport};
mod baud;
use crate::tune::{parse_reply, TuneAction, TuneReply, TUNE_CAP};

/// What the editor shows. Shared with the session thread.
#[derive(Debug, Clone, Default)]
pub struct Live {
    pub connected: bool,
    /// `Some(false)` when the board runs firmware for another schema.
    pub schema_matches: Option<bool>,
    /// Latest value per table entry.
    pub values: Vec<Option<Value>>,
    /// Latest string per [`DebugTable::texts`] entry.
    pub texts: Vec<Option<String>>,
    /// Forced values per table entry, as requested by the host.
    pub forced: Vec<Option<Value>>,
    /// History of each entry for charts: (seconds since start, value).
    pub history: Vec<Vec<(f64, f64)>>,
    /// Per-output cursor, including samples evicted from history.
    pub history_total: Vec<u64>,
    /// Ordinary serial output of the sketch, newest last; the oldest lines are dropped.
    pub console: Vec<String>,
    /// Console lines received since the start, dropped ones included.
    pub console_total: u64,
    journal_open: bool,
    journal_lines: VecDeque<String>,
    /// Problems to show to the user (connection lost, wrong schema).
    pub status: String,
    pub frames: u64,
    /// The board sends changes of 0/1 outputs with their time: the history of those is exact,
    /// so the editor may show them as they were a moment ago instead of the last sample.
    pub events: bool,
    /// The board supports high-frequency numeric capture (`caps=scope`).
    pub scope: bool,
    pub scope_mask: bool,
    pub watch_mask: bool,
    pub observation: Option<Observation>,
    observation_rev: u64,
    /// Rounded average frequency for visible Boolean outputs.
    pub rate_hz: BTreeMap<usize, u32>,
    /// Table entries currently subscribed to `scope` capture.
    pub scope_entries: Vec<usize>,
    /// Zero of the time of `history` (the start of the session); only the master session sets it.
    pub clock: Option<std::time::Instant>,
    /// Latest cycle time report of the board.
    pub stats: Option<Stats>,
    /// Board time since boot from the last complete list, independent of module statistics.
    pub uptime_ms: Option<u64>,
    /// The firmware is locked with a password and has not let this session in.
    pub needs_password: bool,
    /// `Project::content_hash` of the project the firmware was built from; `None`
    /// until the board has told it (and for a firmware that cannot).
    pub project_hash: Option<[u8; 8]>,
    /// Address of the board in the network, as the master firmware reports it.
    pub address: Option<String>,
    /// `id=` of the master firmware: its fingerprint; `None` for a master that does not tell.
    pub master_id: Option<String>,
    pub baud_rate: Option<u32>,
    /// Whether the current firmware advertises reading text samples (unknown before list).
    pub text_watch: Option<bool>,
    /// `modcaps=` of the master: what it offers to modules, among them its CPU (`rv32imc`,
    /// `xtensa-esp32`); empty for a master that does not tell.
    pub modcaps: Vec<String>,
    /// `native=` of the master firmware: native parts of blocks built in, (type, instances).
    pub master_natives: Vec<(String, u32)>,
    /// `safe=` of the master: bad resets in a row after which it started no stored module;
    /// `None` while it runs normally (or does not tell).
    pub master_safe: Option<u32>,
    /// Flash (NVS) write counters of the master, from the `nvs` line of its `info` answer.
    pub nvs: Option<NvsStats>,
    /// Reason of the last restart of the master from the `reset=` line of `info`
    /// (`panic`, `int_wdt`, `poweron`, ...); `None` until told.
    pub master_reset: Option<String>,
    pub master_bad_boots: Option<u32>,
    /// Watchdog trip info from `trip=<tag>` on the `reset=` line (e.g. `scan:200`).
    pub master_trip: Option<String>,
    /// Advanced on every transport connection; dialog edits cannot cross a reconnect.
    pub tune_epoch: u64,
    /// Disabled as soon as the owner closes this debugging session.
    pub tune_open: bool,
    /// Image CRCs most recently observed in a complete list reply.
    pub module_crcs: BTreeMap<String, u32>,
}

impl Live {
    pub fn observes(&self, index: usize) -> bool {
        self.observation
            .as_ref()
            .is_none_or(|o| o.numbers.contains(&index))
    }
    pub fn observes_text(&self, index: usize) -> bool {
        self.observation
            .as_ref()
            .is_none_or(|o| o.texts.contains(&index))
    }

    fn set_observation(&mut self, next: Option<Observation>) {
        if self.observation == next {
            return;
        }
        let old = core::mem::replace(&mut self.observation, next);
        self.observation_rev = self.observation_rev.wrapping_add(1);
        for i in 0..self.values.len() {
            if old.as_ref().is_none_or(|o| o.numbers.contains(&i)) != self.observes(i) {
                self.values[i] = None;
                self.history[i].clear();
                self.history_total[i] = self.history_total[i].saturating_add(HISTORY as u64 + 1);
                self.rate_hz.remove(&i);
            }
        }
        for i in 0..self.texts.len() {
            if old.as_ref().is_none_or(|o| o.texts.contains(&i)) != self.observes_text(i) {
                self.texts[i] = None;
            }
        }
    }

    /// Console lines that came after the first `seen` ones (counted by `console_total`).
    pub fn console_after(&self, seen: u64) -> &[String] {
        let fresh = self.console_total.saturating_sub(seen);
        let fresh = usize::try_from(fresh).unwrap_or(usize::MAX);
        &self.console[self.console.len().saturating_sub(fresh)..]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub numbers: Vec<usize>,
    pub texts: Vec<usize>,
}

#[derive(Debug, Clone)]
pub enum Command {
    /// A browser command must never cross a reconnect or a project change.
    PanelForce {
        epoch: u64,
        index: usize,
        value: Value,
    },
    Force {
        index: usize,
        value: Option<Value>,
    },
    Set {
        index: usize,
        value: Value,
    },
    ReleaseAll,
    /// Reset the cycle time maxima on the board.
    ResetStats,
    /// Subscribe or unsubscribe a numeric table entry in the board's `scope` ring buffer.
    Scope {
        index: usize,
        on: bool,
    },
    /// Clear all `scope` subscriptions on the board.
    ScopeClear,
    /// Plot entries first, followed by outputs in the visible viewport.
    Visible {
        precise: Vec<usize>,
        rate: Vec<usize>,
    },
    /// None means full observation. Scope channels are included in selection by the editor.
    Observe(Option<Observation>),
    Journal(bool),
    /// Bytes typed in the debug console (line ending included).
    TextIn(Vec<u8>),
    /// A new password for a locked firmware (after "needs password" or "wrong password").
    Password(String),
    Tune(TuneRequest),
    Stop,
}

#[derive(Debug, Clone)]
pub struct TuneRequest {
    epoch: u64,
    module: String,
    slot: usize,
    action: TuneAction,
    deadline: Instant,
    reply: Sender<Result<TuneReply, String>>,
}

const TUNE_DEADLINE: Duration = Duration::from_secs(3);
static NEXT_TUNE_REQUEST: AtomicU32 = AtomicU32::new(1);

/// Points of one chart; a fast blink makes two points per change.
const HISTORY: usize = 6000;
const CONSOLE: usize = 500;
/// How often the board is asked which modules it runs.
const LIST_EVERY: Duration = Duration::from_secs(1);
/// Bytes in one `tin` line (the master takes up to 128).
const TIN_CHUNK: usize = 128;
/// How often the board is asked for `info` (flash wear counters).
const INFO_EVERY: Duration = Duration::from_secs(10);
/// Pause between two polls of the board.
const POLL: Duration = Duration::from_millis(150);
/// The board is considered silent after this long without an answer.
const SILENT: Duration = Duration::from_secs(3);

/// A module on the board and where its watched signals go in the debug table.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleMap {
    pub name: String,
    /// Table entry of each watched slot of the module, in the order of `output_i/f(slot, v)`;
    /// `None` for a slot the table does not show (strings).
    pub slots: Vec<Option<usize>>,
    /// Debug table text entry for each separately polled text slot.
    pub text_slots: Vec<Option<usize>>,
    /// CRC-32 of the module bytes; the board reports the same for what it runs.
    pub crc: u32,
    /// CRC-32 of the image actually uploaded when it differs from the WASM (AOT);
    /// the board reports it instead of `crc`.
    pub image_crc: Option<u32>,
    /// Number of the sheet the module runs, for the diagnostics table.
    pub sheet: u32,
}

/// One module of the `list` answer.
#[derive(Debug, Clone, Default)]
struct ModStat {
    name: String,
    steps: u32,
    /// `us=<last>/<max>/<longest gap between steps>/<sum>`; `None` for an older master.
    us: Option<[u32; 4]>,
    /// `qlost=<n>`: event messages dropped from the module queue; 0 for an older master.
    qlost: u32,
    /// `mem=`, `code=`, `wasm=`: heap the module takes; `None` for an older master.
    memory: Option<ModuleMemory>,
}

/// What the polling thread remembers between lines of the board.
#[derive(Default)]
struct Aux {
    /// The master sends changes of 0/1 outputs with their time (`caps=ev`).
    events: bool,
    fast_events_until: Option<Instant>,
    /// The master captures changes of subscribed numeric outputs (`caps=scope`).
    scope: bool,
    text_watch: bool,
    /// Modules of the running `list` answer.
    mods: Vec<ModStat>,
    free_heap: u32,
    /// `largest=` and `min=` of the `free=` line, `stack=` line; zero / empty for an older master.
    largest: u32,
    min_free: u32,
    /// Optional 64-bit `uptime_ms=` field on the `free=` line.
    uptime_ms: Option<u64>,
    stacks: Vec<(String, u32)>,
    /// `cycle` line of the running `list` answer.
    cycle: Option<crate::protocol::CycleStats>,
    /// Per module: steps and summed step time at the previous report.
    prev: BTreeMap<String, (u32, u32)>,
    prev_at: Option<Instant>,
    /// Inside the `info` answer (between its `master=` line and `end`).
    in_info: bool,
    /// `safe=` line was seen in the current `list` answer.
    saw_safe: bool,
    /// Stable anchor mapping the board's `ev` millisecond clock to session seconds:
    /// `(board_ms, session_s)`. Keeps pulse intervals immune to USB/serial receive jitter.
    board_clock: Option<(u32, f64)>,
    rate_prev: BTreeMap<usize, RateWindow>,
    observation_rev: u64,
    rate_selection: Option<Observation>,
}

// Two seconds of cumulative rise counts, independent of USB poll jitter.
const RATE_WINDOW_MS: u32 = 2000;
const RATE_STOP_MS: u32 = 1000;
#[derive(Debug, Default)]
struct RateWindow {
    points: VecDeque<(u32, u32, u32)>,
    last_rise_ms: u32,
}
impl RateWindow {
    fn observe(&mut self, now: u32, steps: u32, count: u32, old: Option<u32>) -> Option<u32> {
        if let Some(&(ms, prev_steps, prev_count)) = self.points.back() {
            let dt = now.wrapping_sub(ms);
            // A gap of an entire rate window can span a board watch sleep.
            if dt >= RATE_WINDOW_MS || steps < prev_steps || count < prev_count {
                self.points.clear();
                self.last_rise_ms = now;
                self.points.push_back((now, steps, count));
                return None;
            }
            if dt < 20 {
                return old;
            }
            // A module output can register at most one rising transition in a step.
            if count - prev_count > steps - prev_steps {
                return old;
            }
            if count > prev_count {
                self.last_rise_ms = now;
            } else if old.is_some() && now.wrapping_sub(self.last_rise_ms) < RATE_STOP_MS {
                self.points.push_back((now, steps, count));
                while self.points.len() > 2 && now.wrapping_sub(self.points[1].0) >= RATE_WINDOW_MS
                {
                    self.points.pop_front();
                }
                return old;
            }
        } else {
            self.last_rise_ms = now;
        }
        self.points.push_back((now, steps, count));
        while self.points.len() > 2 && now.wrapping_sub(self.points[1].0) >= RATE_WINDOW_MS {
            self.points.pop_front();
        }
        // Explicitly stop only after one whole second of board time without a rise.
        if now.wrapping_sub(self.last_rise_ms) >= RATE_STOP_MS {
            return None;
        }
        let (first_ms, _, first_count) = *self.points.front()?;
        let dt = now.wrapping_sub(first_ms);
        if dt < 150 {
            return old;
        }
        if count - first_count < 2 {
            return if dt >= RATE_WINDOW_MS { None } else { old };
        }
        let rate = f64::from(count - first_count) * 1000.0 / f64::from(dt);
        // Entry/exit are deliberately different: an actual 5 Hz signal must not flicker.
        let threshold = if old.is_some() { 3.5 } else { 4.5 };
        if rate < threshold {
            return if dt >= RATE_WINDOW_MS { None } else { old };
        }
        if let Some(hz) = old {
            // Within one count of the window boundary, keep the established display.
            if (rate - f64::from(hz)).abs() <= 750.0 / f64::from(dt) + 1e-6 {
                return old;
            }
        }
        // Once established, use the cumulative window, not one short poll.
        Some(rate.round() as u32)
    }
}

/// Debugging session with the master firmware: same shape as [`crate::Session`].
pub struct MasterSession {
    live: Arc<Mutex<Live>>,
    tx: Sender<Command>,
    thread: Option<thread::JoinHandle<()>>,
}

impl MasterSession {
    pub fn start(
        table: DebugTable,
        modules: Vec<ModuleMap>,
        connect: Connector,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let n = table.entries.len();
        let live = Arc::new(Mutex::new(Live {
            values: vec![None; n],
            texts: vec![None; table.texts.len()],
            forced: vec![None; n],
            history: vec![Vec::new(); n],
            history_total: vec![0; n],
            status: "Подключение...".into(),
            tune_open: true,
            ..Default::default()
        }));
        let (tx, rx) = mpsc::channel();
        let shared = live.clone();
        let thread = thread::spawn(move || run(table, modules, connect, rx, shared, wake));
        Self {
            live,
            tx,
            thread: Some(thread),
        }
    }

    pub fn snapshot(&self) -> Live {
        self.live.lock().expect("live state").clone()
    }

    /// Read selected history slices without cloning every signal and console line.
    pub fn read_live<T>(&self, read: impl FnOnce(&Live) -> T) -> T {
        read(&self.live.lock().expect("live state"))
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    /// Refreshes capture and drains only rows received since the previous refresh.
    pub fn diagnostic_journal(&self, open: bool) -> Result<Vec<String>, String> {
        let mut live = self.live.lock().expect("live state");
        if !open {
            if std::mem::take(&mut live.journal_open) {
                live.journal_lines.clear();
                let _ = self.tx.send(Command::Journal(false));
            }
            return Ok(Vec::new());
        }
        if !live.connected || live.needs_password {
            return Err("Подключите отладку платы".into());
        }
        if !live.modcaps.iter().any(|cap| cap == "journal1") {
            return Err("Журнал требует обновлённой мастер-прошивки".into());
        }
        live.journal_open = true;
        self.tx
            .send(Command::Journal(true))
            .map_err(|_| "Сеанс отладки завершён".to_owned())?;
        Ok(live.journal_lines.drain(..).collect())
    }

    pub fn tune_epoch(&self) -> Result<u64, String> {
        self.read_live(tune_epoch)
    }

    /// Waits for a correlated board reply, never retries the write.
    pub fn tune(
        &self,
        epoch: u64,
        module: String,
        slot: usize,
        action: TuneAction,
    ) -> Result<TuneReply, String> {
        if self.tune_epoch()? != epoch {
            return Err("Сеанс отладки изменился. Откройте параметры заново".into());
        }
        let (reply, answer) = mpsc::channel();
        self.tx
            .send(Command::Tune(TuneRequest {
                epoch,
                module,
                slot,
                action,
                deadline: Instant::now() + TUNE_DEADLINE,
                reply,
            }))
            .map_err(|_| "Сеанс отладки завершён".to_owned())?;
        answer
            .recv_timeout(TUNE_DEADLINE)
            .map_err(|_| tune_timeout())?
    }

    pub fn disable_tuning(&self) {
        self.live.lock().expect("live state").tune_open = false;
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.disable_tuning();
        let _ = self.tx.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for MasterSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(
    table: DebugTable,
    modules: Vec<ModuleMap>,
    connect: Connector,
    rx: Receiver<Command>,
    live: Arc<Mutex<Live>>,
    wake: impl Fn(),
) {
    let started = Instant::now();
    live.lock().expect("live state").clock = Some(started);
    let mut allow_fast = true;
    loop {
        let mut port = match connect() {
            Ok(port) => port,
            Err(e) => {
                set_status(&live, false, format!("Нет связи с платой: {e}"));
                wake();
                if wait_or_stop(&rx, Duration::from_secs(1)) {
                    return;
                }
                continue;
            }
        };
        set_status(&live, true, "Подключено, ждём мастер-прошивку...".into());
        wake();
        let mut speed = baud::Speed::new(allow_fast);
        let result = serve(
            &table,
            &modules,
            started,
            port.as_mut(),
            &rx,
            &live,
            &wake,
            &mut speed,
        );
        if speed.attempted() {
            allow_fast = false;
            speed.restore(port.as_mut());
        }
        match result {
            Ok(true) => return,
            Ok(false) => set_status(
                &live,
                false,
                "Мастер не отвечает: на плате другая прошивка? Переподключение...".into(),
            ),
            Err(e) => set_status(&live, false, format!("Связь потеряна: {e}")),
        }
        wake();
        if wait_or_stop(&rx, Duration::from_millis(500)) {
            return;
        }
    }
}

fn tune_timeout() -> String {
    "Нет подтверждения платы. Проверьте текущее значение перед повторной записью".into()
}

fn tune_epoch(live: &Live) -> Result<u64, String> {
    if !live.tune_open
        || !live.connected
        || live.schema_matches != Some(true)
        || live.needs_password
    {
        return Err("Нет активной отладки текущей схемы на плате".into());
    }
    if !live.modcaps.iter().any(|cap| cap == TUNE_CAP) {
        return Err(
            "Мастер-прошивка не поддерживает параметры отладки. Обновите её до сборки с tune1"
                .into(),
        );
    }
    Ok(live.tune_epoch)
}

fn tune_line(
    req: &TuneRequest,
    id: u32,
    modules: &[ModuleMap],
    live: &Live,
) -> Result<String, String> {
    if Instant::now() >= req.deadline {
        return Err("Запрос просрочен и не отправлен".into());
    }
    if tune_epoch(live)? != req.epoch {
        return Err("Сеанс отладки изменился. Откройте параметры заново".into());
    }
    let module = modules
        .iter()
        .find(|m| m.name == req.module)
        .ok_or_else(|| "Модуль не входит в текущую схему".to_owned())?;
    let crc = live
        .module_crcs
        .get(&module.name)
        .copied()
        .filter(|&crc| crc == module.crc || Some(crc) == module.image_crc)
        .ok_or_else(|| "Образ модуля на плате изменился".to_owned())?;
    req.action
        .line(id, &module.name, crc, req.slot)
        .ok_or_else(|| "Неверный параметр отладки".to_owned())
}

struct PendingTune {
    id: u32,
    req: TuneRequest,
}

/// Longest board line kept; longer ones are dropped.
const MAX_LINE: usize = 4096;

/// Polls the board until asked to stop (`true`) or until it stops answering (`false`).
#[allow(clippy::too_many_arguments)]
fn serve(
    table: &DebugTable,
    modules: &[ModuleMap],
    started: Instant,
    port: &mut dyn Transport,
    rx: &Receiver<Command>,
    live: &Arc<Mutex<Live>>,
    wake: &impl Fn(),
    speed: &mut baud::Speed,
) -> io::Result<bool> {
    let mut buf = [0u8; 1024];
    let mut line = Vec::new();
    // The current line passed MAX_LINE: it is dropped at its newline.
    let mut overlong = false;
    // Modules asked and not yet answered, oldest first.
    let mut asked: Vec<usize> = Vec::new();
    let mut last_rx = Instant::now();
    let mut last_poll = Instant::now() - POLL;
    let mut visible = None;
    let mut last_list = Instant::now() - LIST_EVERY;
    let mut last_info = Instant::now() - INFO_EVERY;
    let mut running: Vec<(String, u32)> = Vec::new();
    let mut aux = Aux::default();
    let text_slots: Vec<_> = modules
        .iter()
        .enumerate()
        .flat_map(|(i, module)| {
            module
                .text_slots
                .iter()
                .enumerate()
                .filter_map(move |(slot, entry)| entry.map(|_| (i, slot)))
        })
        .collect();
    let mut next_text = 0;
    let mut last_text_poll = Instant::now() - POLL;
    let mut tuning: Option<PendingTune> = None;
    loop {
        speed.tick(port)?;
        if !speed.pending() {
            if tuning
                .as_ref()
                .is_some_and(|p| p.req.deadline <= Instant::now())
            {
                if let Some(p) = tuning.take() {
                    let _ = p.req.reply.send(Err(tune_timeout()));
                }
            }
            loop {
                match rx.try_recv() {
                    Ok(Command::Stop) | Err(TryRecvError::Disconnected) => {
                        if aux.scope {
                            let _ = port.write_all(b"scope clear\n");
                        }
                        if live.lock().expect("live state").journal_open {
                            // Try to stop capture immediately; the board's lease covers a lost link.
                            let _ = port.write_all(b"journal off\n");
                        }
                        return Ok(true);
                    }
                    Ok(Command::Tune(req)) => {
                        if tuning.is_some() {
                            let _ = req
                                .reply
                                .send(Err("Другой запрос параметра ещё выполняется".into()));
                            continue;
                        }
                        let id = NEXT_TUNE_REQUEST.fetch_add(1, Ordering::Relaxed);
                        // Closing the session and sending a tune command cannot pass each other:
                        // disable_tuning takes this same lock. Firmware also checks the exact CRC.
                        let l = live.lock().expect("live state");
                        match tune_line(&req, id, modules, &l) {
                            Ok(line) => {
                                if let Err(e) = port.write_all(line.as_bytes()) {
                                    let _ = req.reply.send(Err(tune_timeout()));
                                    return Err(e);
                                }
                                tuning = Some(PendingTune { id, req });
                            }
                            Err(e) => {
                                let _ = req.reply.send(Err(e));
                            }
                        }
                    }
                    Ok(command) => {
                        match &command {
                            Command::Visible { .. } => visible = Some(command.clone()),
                            Command::ScopeClear | Command::Scope { .. } => visible = None,
                            _ => {}
                        }
                        send_command(command, table, modules, port, live)?;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if last_list.elapsed() >= LIST_EVERY {
                port.write_all(
                    b"list
",
                )?;
                last_list = Instant::now();
            } else if last_info.elapsed() >= INFO_EVERY {
                port.write_all(
                    b"info
",
                )?;
                last_info = Instant::now();
            }
            // A missing numeric reply must not hold polling open indefinitely, even if the
            // board keeps sending unrelated console traffic.
            if !asked.is_empty() && last_poll.elapsed() > Duration::from_secs(1) {
                asked.clear();
            }
            let (poll_safe, has_scope) = {
                let l = live.lock().expect("live state");
                (l.master_safe.is_some(), !l.scope_entries.is_empty())
            };
            let interval = if aux
                .fast_events_until
                .is_some_and(|until| Instant::now() < until)
            {
                Duration::from_millis(40)
            } else {
                POLL
            };
            if asked.is_empty() && last_poll.elapsed() >= interval && !poll_safe {
                // A suspended PC or a stalled transport can outlive board
                // subscriptions without fully disconnecting the session.
                if last_poll.elapsed() >= Duration::from_secs(1) {
                    if let Some(command) = &visible {
                        send_command(command.clone(), table, modules, port, live)?;
                    }
                }
                if aux.scope && has_scope {
                    port.write_all(b"scope read\n")?;
                }
                for (i, m) in modules.iter().enumerate() {
                    let omitted = {
                        let l = live.lock().expect("live state");
                        l.observation.is_some()
                            && !m.slots.iter().flatten().any(|&entry| l.observes(entry))
                    };
                    if omitted {
                        continue;
                    }
                    // Events first: the answer to `out` then never comes before older changes.
                    if aux.events {
                        port.write_all(format!("ev {}\n", m.name).as_bytes())?;
                    }
                    port.write_all(format!("out {} {}\n", m.name, m.slots.len()).as_bytes())?;
                    asked.push(i);
                }
                last_poll = Instant::now();
            }
            // Text responses carry their own module and slot. They do not depend on the FIFO
            // used to match unnamed numeric replies.
            if aux.text_watch && last_text_poll.elapsed() >= POLL && !poll_safe {
                let chosen = {
                    let l = live.lock().expect("live state");
                    (0..text_slots.len()).find_map(|_| {
                        let &(i, slot) = text_slots.get(next_text)?;
                        next_text = (next_text + 1) % text_slots.len();
                        modules[i].text_slots[slot]
                            .filter(|&entry| l.observes_text(entry))
                            .map(|_| (i, slot))
                    })
                };
                if let Some((i, slot)) = chosen {
                    port.write_all(format!("text {} {}\n", modules[i].name, slot).as_bytes())?;
                }
                last_text_poll = Instant::now();
            }
        }
        let n = port.read(&mut buf)?;
        if n == 0 {
            if last_rx.elapsed() > SILENT {
                return Ok(false);
            }
            continue;
        }
        last_rx = Instant::now();
        let mut changed = false;
        for &b in &buf[..n] {
            if b != b'\n' {
                if line.len() < MAX_LINE {
                    line.push(b);
                } else {
                    overlong = true;
                }
                continue;
            }
            if std::mem::take(&mut overlong) {
                line.clear();
                continue;
            }
            let text = String::from_utf8_lossy(&line).trim().to_owned();
            line.clear();
            if let Some(rate) = speed.receive(&text, port)? {
                let mut state = live.lock().expect("live state");
                changed |= state.baud_rate != rate;
                state.baud_rate = rate;
            }
            if matches!(text.as_str(), "baud ready" | "baud 460800") {
                continue;
            }
            if let Some(row) = text.strip_prefix("journal> ") {
                let mut l = live.lock().expect("live state");
                if l.journal_open {
                    if l.journal_lines.len() == CONSOLE {
                        l.journal_lines.pop_front();
                    }
                    l.journal_lines.push_back(row.to_owned());
                }
                continue;
            }
            if let Some((id, reply)) = parse_reply(&text) {
                if tuning.as_ref().is_some_and(|p| p.id == id) {
                    if let Some(p) = tuning.take() {
                        let _ = p.req.reply.send(reply);
                    }
                }
                continue;
            }
            changed |= handle_line(
                &text,
                table,
                modules,
                &mut asked,
                &mut running,
                &mut aux,
                started,
                live,
            );
        }
        if changed {
            wake();
        }
    }
}

/// Handles one line of the board; `true` if the shown data changed.
#[allow(clippy::too_many_arguments)]
fn handle_line(
    text: &str,
    table: &DebugTable,
    modules: &[ModuleMap],
    asked: &mut Vec<usize>,
    running: &mut Vec<(String, u32)>,
    aux: &mut Aux,
    started: Instant,
    live: &Arc<Mutex<Live>>,
) -> bool {
    let mut l = live.lock().expect("live state");
    // `info` answer (asked now and then for the flash wear): only its `nvs` line is used, the
    // rest, and the closing `end`, must not reach the `list` handling or the console.
    if text.starts_with("master=") {
        aux.in_info = true;
        return false;
    }
    if aux.in_info {
        if text == "end" {
            aux.in_info = false;
        } else if let Some(rest) = text.strip_prefix("reset=") {
            let mut words = rest.split_whitespace();
            let reason = words.next().filter(|r| !r.is_empty()).map(str::to_owned);
            let bad = words
                .clone()
                .find_map(|w| w.strip_prefix("bad="))
                .and_then(|v| v.parse().ok());
            let trip = words
                .find_map(|w| w.strip_prefix("trip="))
                .filter(|t| !t.is_empty())
                .map(str::to_owned);
            let changed =
                l.master_reset != reason || l.master_bad_boots != bad || l.master_trip != trip;
            l.master_reset = reason;
            l.master_bad_boots = bad;
            l.master_trip = trip;
            return changed;
        } else if let Some(nvs) = NvsStats::parse(text) {
            let changed = l.nvs.as_ref() != Some(&nvs);
            l.nvs = Some(nvs);
            return changed;
        }
        return false;
    }
    // `list` answer: `<name> run|stop steps=.. restarts=.. out0=.. crc=<hex>`, then `end`.
    if let Some((head, crc)) = text.rsplit_once(" crc=") {
        let name = head.split_whitespace().next().unwrap_or_default();
        let crc = u32::from_str_radix(crc.trim(), 16).unwrap_or(0);
        running.push((name.to_owned(), crc));
        aux.mods.push(parse_module_stat(name, head));
        return false;
    }
    if let Some(caps) = text.strip_prefix("caps=") {
        aux.events = caps.split(',').any(|c| c.trim() == "ev");
        aux.scope = caps.split(',').any(|c| c.trim() == "scope_stream");
        aux.text_watch = caps.split(',').any(|c| c.trim() == "text");
        l.events = aux.events;
        l.scope = aux.scope;
        l.scope_mask = caps.split(',').any(|c| c.trim() == "scope_mask");
        l.watch_mask = caps.split(',').any(|c| c.trim() == "watch_mask");
        l.text_watch = Some(aux.text_watch);
        return false;
    }
    // `list` answer: what the master offers to modules; the editor reads it before uploads, so
    // here it is only kept out of the console.
    if let Some(caps) = text.strip_prefix("modcaps=") {
        let caps: Vec<String> = caps.split(',').map(|c| c.trim().to_owned()).collect();
        let changed = l.modcaps != caps;
        l.modcaps = caps;
        return changed;
    }
    // `list` answer: `free=<bytes> largest=<bytes> min=<bytes> [uptime_ms=<ms>]`.
    if let Some(rest) = text.strip_prefix("free=") {
        let mut words = rest.split_whitespace();
        aux.free_heap = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
        aux.uptime_ms = None;
        for word in words {
            if let Some(v) = word.strip_prefix("largest=") {
                aux.largest = v.parse().unwrap_or(0);
            } else if let Some(v) = word.strip_prefix("min=") {
                aux.min_free = v.parse().unwrap_or(0);
            } else if let Some(v) = word.strip_prefix("uptime_ms=") {
                aux.uptime_ms = v.parse().ok();
            }
        }
        return false;
    }
    // `list` answer: `cycle period=<µs> steps=<n> gap=<µs> over=<n> late50=<n> late100=<n>`.
    if let Some(rest) = text.strip_prefix("cycle ") {
        aux.cycle = Some(crate::protocol::CycleStats::parse(rest));
        return false;
    }
    // `list` answer: `stack=<task>:<bytes never used>,...`.
    if let Some(rest) = text.strip_prefix("stack=") {
        aux.stacks = rest
            .split(',')
            .filter_map(|item| {
                let (task, left) = item.trim().split_once(':')?;
                Some((task.to_owned(), left.parse().ok()?))
            })
            .collect();
        return false;
    }
    if text == "end" {
        l.stats = make_stats(aux, modules);
        l.uptime_ms = aux.uptime_ms.take();
        let saw_safe = std::mem::take(&mut aux.saw_safe);
        if !saw_safe {
            l.master_safe = None;
        }
        let missing = modules.iter().find(|m| {
            !running
                .iter()
                .any(|(n, c)| *n == m.name && (*c == m.crc || Some(*c) == m.image_crc))
        });
        l.connected = true;
        l.schema_matches = Some(missing.is_none());
        l.module_crcs = running.iter().cloned().collect();
        if missing.is_some() {
            l.texts.fill(None);
        }
        l.status = if let Some(m) = missing {
            // The CRCs tell a stale module from a mismatch of what the editor expects.
            let board = running
                .iter()
                .find(|(n, _)| *n == m.name)
                .map_or("нет".to_owned(), |(_, c)| format!("{c:08x}"));
            format!(
                "Модуль «{}» на плате не совпадает со схемой: залейте модули (📦) \
                 (crc на плате {board}, в схеме {:08x}{})",
                m.name,
                m.crc,
                m.image_crc
                    .map_or(String::new(), |c| format!(", образ {c:08x}"))
            )
        } else if let Some(bad) = l.master_safe {
            let trip_hint = match l
                .master_trip
                .as_deref()
                .and_then(|t| t.strip_prefix("scan:"))
            {
                Some(ms) => format!(" (сторож шага {ms} мс)"),
                None => String::new(),
            };
            format!("Безопасный режим: после {bad} сбоев подряд модули остановлены{trip_hint}")
        } else {
            String::new()
        };
        running.clear();
        return true;
    }
    if let Some(rest) = text.strip_prefix("text ") {
        return aux.text_watch
            && l.schema_matches == Some(true)
            && apply_text_sample(rest, modules, &mut l);
    }
    // Changes of 0/1 outputs since the previous `ev`:
    // `ev <name> <board ms now> <lost> <slot>:<value>:<board ms> ...`.
    if let Some(rest) = text.strip_prefix("ev ") {
        let t_rx = started.elapsed().as_secs_f64();
        return apply_events(rest, t_rx, table, modules, aux, &mut l);
    }
    // Captured numeric samples since the previous `scope read`:
    // `scope <board ms now> <lost> <module>:<slot>:<hex_word>:<board ms> ...`.
    if let Some(rest) = text.strip_prefix("scope ") {
        let t_rx = started.elapsed().as_secs_f64();
        return apply_scope(rest, t_rx, table, modules, aux, &mut l);
    }
    if let Some(rest) = text.strip_prefix("rate ") {
        return apply_rates(rest, table, modules, aux, &mut l);
    }
    if let Some(words) = text.strip_prefix("out") {
        let Some(&m) = asked.first() else {
            return false;
        };
        asked.remove(0);
        let t = started.elapsed().as_secs_f64();
        for (slot, word) in words.split_whitespace().enumerate() {
            let Some(Some(i)) = modules[m].slots.get(slot) else {
                continue;
            };
            if !l.observes(*i) {
                continue;
            }
            let Ok(raw) = u32::from_str_radix(word, 16) else {
                continue;
            };
            let v = Value::from_raw(table.entries[*i].ty, raw);
            l.values[*i] = Some(v);
            let y = match v {
                Value::Bool(b) => f64::from(u8::from(b)),
                Value::Int(x) => f64::from(x),
                Value::Float(x) => f64::from(x),
            };
            let scope_active = aux.scope && l.scope_entries.contains(i);
            let h = &mut l.history[*i];
            // With events the chart of a 0/1 signal is drawn from them; the sample only
            // corrects a state the events did not tell (a lost event, a forced value).
            if aux.events && matches!(v, Value::Bool(_)) && h.last().is_some_and(|p| p.1 == y) {
                continue;
            }
            // With active `scope` capture on a numeric entry, history comes from `scope read`.
            if scope_active && !h.is_empty() {
                continue;
            }
            push_point(&mut l, *i, t, y);
        }
        l.frames += 1;
        return true;
    }
    // `list` answer: the address of the board, absent while it has none.
    if let Some(ip) = text.strip_prefix("ip=") {
        let ip = ip.trim().to_owned();
        let changed = l.address.as_deref() != Some(ip.as_str());
        l.address = Some(ip);
        return changed;
    }
    // `list` answer: what this master is (`id=<hex>`) and which native parts of blocks it has
    // (`native=<type>:<instances>,...`).
    if let Some(id) = text.strip_prefix("id=") {
        let id = id.trim().to_owned();
        let changed = l.master_id.as_deref() != Some(id.as_str());
        l.master_id = Some(id);
        return changed;
    }
    // `list` answer of a master in safe mode: how many bad resets in a row stopped its modules.
    if let Some(n) = text.strip_prefix("safe=") {
        let n = n.trim().parse().ok();
        let changed = l.master_safe != n;
        l.master_safe = n;
        aux.saw_safe = n.is_some();
        return changed;
    }
    if let Some(list) = text.strip_prefix("native=") {
        l.master_natives = list
            .split(',')
            .filter_map(|item| {
                let (kind, count) = item.trim().split_once(':')?;
                Some((kind.to_owned(), count.parse().ok()?))
            })
            .collect();
        return true;
    }
    if text == "ok" || text.is_empty() {
        return false;
    }
    // The answer to `tin` when the input ring of the master has no room: the line was not taken.
    let text = if text == "err full" {
        "Ввод не принят: буфер ввода платы полон, повторите строку"
    } else {
        text
    };
    // Only an unnamed numeric reply consumes an entry. A delayed text
    // sample must not shift another module's output into this module's slots.
    if text == "err watch pending" || text == "err text pending" {
        if text == "err watch pending" && !asked.is_empty() {
            asked.remove(0);
        }
        return false;
    }
    if text.starts_with("err no such module") {
        // The answer to the request for the oldest unanswered module.
        let name = asked
            .first()
            .map_or(String::new(), |&m| modules[m].name.clone());
        if !asked.is_empty() {
            asked.remove(0);
        }
        if l.master_safe.is_some() {
            return false;
        }
        l.status = format!("На плате нет модуля «{name}»: залейте модули (📦)");
        return true;
    }
    l.console.push(text.to_owned());
    let excess = l.console.len().saturating_sub(CONSOLE);
    l.console.drain(..excess);
    l.console_total += 1;
    true
}

/// A point of a chart; the oldest ones go when there are too many.
fn push_point(live: &mut Live, index: usize, t: f64, y: f64) {
    let h = &mut live.history[index];
    live.history_total[index] += 1;
    h.push((t, y));
    let excess = h.len().saturating_sub(HISTORY);
    h.drain(..excess);
}

/// `<name> run|stop steps=.. restarts=.. out0=.. us=a/b/c/d` (the part before ` crc=`).
fn parse_module_stat(name: &str, head: &str) -> ModStat {
    let mut m = ModStat {
        name: name.to_owned(),
        ..ModStat::default()
    };
    let num = |v: &str| v.parse::<u32>().ok();
    let (mut mem, mut code, mut wasm, mut accelerated) = (None, None, None, None);
    for word in head.split_whitespace().skip(1) {
        if let Some(v) = word.strip_prefix("mem=") {
            mem = num(v);
        } else if let Some(v) = word.strip_prefix("code=") {
            code = num(v);
        } else if let Some(v) = word.strip_prefix("wasm=") {
            wasm = num(v);
        } else if let Some(v) = word.strip_prefix("mode=") {
            accelerated = match v {
                "aot" => Some(true),
                "interp" => Some(false),
                _ => None,
            };
        } else if let Some(v) = word.strip_prefix("steps=") {
            m.steps = v.parse().unwrap_or(0);
        } else if let Some(v) = word.strip_prefix("qlost=") {
            m.qlost = v.parse().unwrap_or(0);
        } else if let Some(v) = word.strip_prefix("us=") {
            let n: Vec<u32> = v.split('/').filter_map(|x| x.parse().ok()).collect();
            if let Ok(us) = <[u32; 4]>::try_from(n) {
                m.us = Some(us);
            }
        }
    }
    if let (Some(mem), Some(code), Some(wasm)) = (mem, code, wasm) {
        m.memory = Some(ModuleMemory {
            name: name.to_owned(),
            mem,
            code,
            wasm,
            accelerated,
        });
    }
    m
}

/// Cycle figures from the `list` answer that has just ended; cycles are counted per 0.5 s
/// as in the USB debugging, and the master's modules run side by side, so the longest
/// figure of a module is the figure of the board.
fn make_stats(aux: &mut Aux, modules: &[ModuleMap]) -> Option<Stats> {
    let mods = std::mem::take(&mut aux.mods);
    if mods.is_empty() {
        return None;
    }
    let now = Instant::now();
    let dt = aux
        .prev_at
        .map_or(1.0, |t| now.duration_since(t).as_secs_f64())
        .max(0.1);
    aux.prev_at = Some(now);
    let (mut d_max, mut d_all, mut d_sum) = (0u32, 0u64, 0u64);
    let modules_memory: Vec<ModuleMemory> = mods.iter().filter_map(|m| m.memory.clone()).collect();
    let memory =
        (aux.min_free > 0 || !aux.stacks.is_empty() || !modules_memory.is_empty()).then(|| {
            MasterMemory {
                largest: aux.largest,
                min_free: aux.min_free,
                stacks: std::mem::take(&mut aux.stacks),
                modules: modules_memory,
            }
        });
    let mut stats = Stats {
        free_heap: aux.free_heap,
        memory,
        cycle: aux.cycle.take(),
        ..Stats::default()
    };
    for m in &mods {
        stats.bus_lost = stats.bus_lost.saturating_add(m.qlost);
        let sum = m.us.map_or(0, |u| u[3]);
        if let Some(&(steps, total)) = aux.prev.get(&m.name) {
            // Fewer steps than before: the module was restarted.
            let (ds, dsum) = if m.steps < steps {
                (m.steps, sum)
            } else {
                (m.steps - steps, sum.wrapping_sub(total))
            };
            d_max = d_max.max(ds);
            d_all += u64::from(ds);
            d_sum += u64::from(dsum);
        }
        aux.prev.insert(m.name.clone(), (m.steps, sum));
        if let Some([last, max, period, _]) = m.us {
            stats.last_us = stats.last_us.max(last);
            stats.max_us = stats.max_us.max(max);
            stats.period_max_us = stats.period_max_us.max(period);
            if let Some(map) = modules.iter().find(|k| k.name == m.name) {
                stats.sheets.push(SheetStats {
                    sheet: map.sheet,
                    last_us: last,
                    max_us: max,
                });
            }
        }
    }
    stats.cycles = (f64::from(d_max) * 0.5 / dt).round() as u32;
    stats.avg_us = d_sum.checked_div(d_all).map_or(stats.last_us, |v| v as u32);
    stats.sheets.sort_by_key(|s| s.sheet);
    Some(stats)
}

/// Maps the board's millisecond clock to a stable session timestamp anchored on `aux`.
/// Re-anchors only on first packet, board reboot/backwards jump, or large PC sleep drift (> 1 s).
fn board_time(aux: &mut Aux, now_ms: u32, t_rx: f64) -> f64 {
    let mapped = match aux.board_clock {
        Some((prev_ms, prev_t)) => {
            let dt_ms = now_ms.wrapping_sub(prev_ms);
            if dt_ms < 60_000 {
                let est = prev_t + f64::from(dt_ms) / 1000.0;
                if (t_rx - est).abs() <= 1.0 {
                    est
                } else {
                    t_rx
                }
            } else {
                t_rx
            }
        }
        None => t_rx,
    };
    aux.board_clock = Some((now_ms, mapped));
    mapped
}

// Both capture queues hold 64 changes. Leave headroom for bursts.
fn adjust_capture_poll(aux: &mut Aux, words: &mut std::str::SplitWhitespace<'_>) {
    let lost = words
        .next()
        .and_then(|w| w.parse::<u32>().ok())
        .unwrap_or(0);
    if lost > 0 || words.clone().nth(11).is_some() {
        aux.fast_events_until = Some(Instant::now() + Duration::from_secs(3));
    }
}

#[test]
fn capture_poll_accelerates_on_loss_or_dense_packets() {
    let mut aux = Aux::default();
    adjust_capture_poll(&mut aux, &mut "0 a b".split_whitespace());
    assert!(aux.fast_events_until.is_none());
    for line in ["1 a", "0 a b c d e f g h i j k l"] {
        aux.fast_events_until = None;
        let mut words = line.split_whitespace();
        adjust_capture_poll(&mut aux, &mut words);
        assert!(aux.fast_events_until.is_some());
        assert_eq!(words.next(), Some("a"));
    }
}

/// Applies the answer to `ev` (without the word `ev`): every change of a 0/1 output gets its
/// own place on the chart, at the time the board says it happened. Returns `true` if
/// anything was shown.
fn apply_events(
    rest: &str,
    t_rx: f64,
    table: &DebugTable,
    modules: &[ModuleMap],
    aux: &mut Aux,
    l: &mut Live,
) -> bool {
    let mut words = rest.split_whitespace();
    let Some(map) = words
        .next()
        .and_then(|name| modules.iter().find(|m| m.name == name))
    else {
        return false;
    };
    let now: u32 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    adjust_capture_poll(aux, &mut words);
    let board_now = board_time(aux, now, t_rx);
    let mut changed = false;
    for word in words {
        let mut f = word.split(':');
        let (Some(slot), Some(val), Some(ms)) = (
            f.next().and_then(|w| w.parse::<usize>().ok()),
            f.next().and_then(|w| w.parse::<u32>().ok()),
            f.next().and_then(|w| w.parse::<u32>().ok()),
        ) else {
            continue;
        };
        let Some(Some(i)) = map.slots.get(slot) else {
            continue;
        };
        if !l.observes(*i) || table.entries[*i].ty != SignalType::Bool {
            continue;
        }
        let age = f64::from(now.wrapping_sub(ms)) / 1000.0;
        let h = &mut l.history[*i];
        let last = h.last().copied();
        // Never before the previous point, whatever the delay of the line was.
        let t = (board_now - age).max(last.map_or(0.0, |p| p.0));
        let y = f64::from(u8::from(val != 0));
        if let Some((_, prev)) = last.filter(|p| p.1 != y) {
            push_point(l, *i, t, prev);
        }
        push_point(l, *i, t, y);
        l.values[*i] = Some(Value::Bool(val != 0));
        changed = true;
    }
    // The line goes on to board_now, so the chart does not stand still while nothing changes.
    for i in map.slots.iter().flatten() {
        if !l.observes(*i) || table.entries[*i].ty != SignalType::Bool {
            continue;
        }
        let h = &mut l.history[*i];
        if let Some((_, y)) = h.last().copied().filter(|p| p.0 < board_now) {
            // A flat stretch is one segment: only its end moves.
            if h.len() >= 2 && h[h.len() - 2].1 == y {
                h.last_mut().expect("not empty").0 = board_now;
            } else {
                push_point(l, *i, board_now, y);
            }
            changed = true;
        }
    }
    changed
}

/// Apply chronological samples for any subscribed output, without grouping on the MCU.
fn apply_scope(
    rest: &str,
    t_rx: f64,
    table: &DebugTable,
    modules: &[ModuleMap],
    aux: &mut Aux,
    l: &mut Live,
) -> bool {
    let mut words = rest.split_whitespace();
    let Some(now) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
        return false;
    };
    adjust_capture_poll(aux, &mut words);
    let board_now = board_time(aux, now, t_rx);
    let mut changed = false;
    for word in words {
        let mut f = word.split(':');
        let (Some(name), Some(slot), Some(raw), Some(ms), None) = (
            f.next(),
            f.next().and_then(|w| w.parse::<usize>().ok()),
            f.next().and_then(|w| u32::from_str_radix(w, 16).ok()),
            f.next().and_then(|w| w.parse::<u32>().ok()),
            f.next(),
        ) else {
            continue;
        };
        let Some(i) = modules
            .iter()
            .find(|m| m.name == name)
            .and_then(|m| m.slots.get(slot))
            .copied()
            .flatten()
        else {
            continue;
        };
        if !l.observes(i) {
            continue;
        }
        let Some(entry) = table.entries.get(i) else {
            continue;
        };
        let v = Value::from_raw(entry.ty, raw);
        let y = match v {
            Value::Bool(b) => f64::from(u8::from(b)),
            Value::Int(x) => f64::from(x),
            Value::Float(x) => f64::from(x),
        };
        if !y.is_finite() {
            continue;
        }
        let age = f64::from(now.wrapping_sub(ms)) / 1000.0;
        let last = l.history[i].last().copied();
        let t = (board_now - age).max(last.map_or(0.0, |p| p.0));
        if entry.ty == SignalType::Bool {
            if let Some((_, prev)) = last.filter(|p| p.1 != y) {
                push_point(l, i, t, prev);
            }
        }
        push_point(l, i, t, y);
        l.values[i] = Some(v);
        changed = true;
    }
    changed
}

/// One clock and cumulative rising-edge counters, independent of waveform capture.
fn apply_rates(
    rest: &str,
    table: &DebugTable,
    modules: &[ModuleMap],
    aux: &mut Aux,
    l: &mut Live,
) -> bool {
    let mut words = rest.split_whitespace();
    let Some(map) = words
        .next()
        .and_then(|name| modules.iter().find(|m| m.name == name))
    else {
        return false;
    };
    let (Some(now), Some(steps)) = (
        words.next().and_then(|w| w.parse::<u32>().ok()),
        words.next().and_then(|w| w.parse::<u32>().ok()),
    ) else {
        return false;
    };
    if aux.observation_rev != l.observation_rev {
        aux.observation_rev = l.observation_rev;
        aux.rate_prev.retain(|i, _| {
            aux.rate_selection
                .as_ref()
                .is_none_or(|o| o.numbers.contains(i))
                && l.observes(*i)
        });
        aux.rate_selection = l.observation.clone();
    }
    let mut changed = false;
    for word in words {
        let Some((slot, count)) = word.split_once(':') else {
            continue;
        };
        let (Ok(slot), Ok(count)) = (slot.parse::<usize>(), count.parse::<u32>()) else {
            continue;
        };
        let Some(i) = map.slots.get(slot).copied().flatten() else {
            continue;
        };
        if !l.observes(i)
            || table
                .entries
                .get(i)
                .is_none_or(|e| e.ty != SignalType::Bool)
        {
            continue;
        }
        let hz = aux.rate_prev.entry(i).or_default().observe(
            now,
            steps,
            count,
            l.rate_hz.get(&i).copied(),
        );
        let old = match hz {
            Some(hz) => l.rate_hz.insert(i, hz),
            None => l.rate_hz.remove(&i),
        };
        changed |= old != hz;
    }
    changed
}

/// Forcing and releasing: the master keeps the forced value of a module output.
fn send_command(
    command: Command,
    table: &DebugTable,
    modules: &[ModuleMap],
    port: &mut dyn Transport,
    live: &Arc<Mutex<Live>>,
) -> io::Result<()> {
    // Module and slot that show table entry `index`.
    let place = |index: usize| {
        modules.iter().find_map(|m| {
            let slot = m.slots.iter().position(|s| *s == Some(index))?;
            Some((m.name.as_str(), slot))
        })
    };
    match command {
        Command::PanelForce {
            epoch,
            index,
            value,
        } => {
            let current = {
                let l = live.lock().expect("live state");
                l.connected
                    && l.tune_epoch == epoch
                    && l.schema_matches == Some(true)
                    && !l.needs_password
                    && l.master_safe.is_none()
            };
            if !current {
                return Ok(());
            }
            send_command(
                Command::Force {
                    index,
                    value: Some(value),
                },
                table,
                modules,
                port,
                live,
            )
        }
        Command::Force { index, value } => {
            let (Some(entry), Some((name, slot))) = (table.entries.get(index), place(index)) else {
                return Ok(());
            };
            let value = value.map(|v| v.cast(entry.ty));
            live.lock().expect("live state").forced[index] = value;
            let text = match value {
                None => format!(
                    "unforce {name} {slot}
"
                ),
                Some(Value::Float(x)) => format!(
                    "force {name} {slot} f {x}
"
                ),
                Some(Value::Int(x)) => format!(
                    "force {name} {slot} i {x}
"
                ),
                Some(Value::Bool(b)) => format!(
                    "force {name} {slot} i {}
",
                    u8::from(b)
                ),
            };
            port.write_all(text.as_bytes())
        }
        Command::ReleaseAll => {
            live.lock().expect("live state").forced.fill(None);
            for m in modules {
                port.write_all(
                    format!(
                        "unforce {} all
",
                        m.name
                    )
                    .as_bytes(),
                )?;
            }
            Ok(())
        }
        Command::ResetStats => port.write_all(
            b"rmax
",
        ),
        Command::Observe(selection) => {
            let crcs = {
                let l = live.lock().expect("live state");
                if !l.watch_mask || l.schema_matches != Some(true) {
                    return Ok(());
                }
                l.module_crcs.clone()
            };
            for module in modules {
                let Some(crc) = crcs.get(&module.name) else {
                    continue;
                };
                let (numbers, texts) =
                    selection.as_ref().map_or((u128::MAX, u32::MAX), |s| {
                        let numbers = module.slots.iter().take(128).enumerate().fold(
                            0u128,
                            |mask, (slot, i)| {
                                if i.is_some_and(|i| s.numbers.contains(&i)) {
                                    mask | (1 << slot)
                                } else {
                                    mask
                                }
                            },
                        );
                        let texts = module.text_slots.iter().take(32).enumerate().fold(
                            0u32,
                            |mask, (slot, i)| {
                                if i.is_some_and(|i| s.texts.contains(&i)) {
                                    mask | (1 << slot)
                                } else {
                                    mask
                                }
                            },
                        );
                        (numbers, texts)
                    });
                port.write_all(
                    format!(
                        "watch mask {} {crc:08x} {numbers:x} {texts:x}\n",
                        module.name
                    )
                    .as_bytes(),
                )?;
            }
            live.lock().expect("live state").set_observation(selection);
            Ok(())
        }
        Command::Visible { precise, rate } => {
            {
                let l = live.lock().expect("live state");
                if !l.scope || !l.scope_mask || l.schema_matches != Some(true) {
                    return Ok(());
                }
            }
            for module in modules {
                let mut numbers = 0u128;
                let mut bits = 0u128;
                for (slot, index) in module.slots.iter().take(128).enumerate() {
                    let Some(i) = index else { continue };
                    if precise.contains(i) {
                        numbers |= 1 << slot;
                    }
                    if rate.contains(i) && table.entries[*i].ty == SignalType::Bool {
                        bits |= 1 << slot;
                    }
                }
                port.write_all(
                    format!("scope mask {} {numbers:x} {bits:x}\n", module.name).as_bytes(),
                )?;
            }
            let mut l = live.lock().expect("live state");
            l.scope_entries = precise;
            l.rate_hz.retain(|i, _| rate.contains(i));
            Ok(())
        }
        Command::Scope { index, on } => {
            let Some((name, slot)) = place(index) else {
                return Ok(());
            };
            {
                let mut l = live.lock().expect("live state");
                if on {
                    if !l.scope_entries.contains(&index) {
                        l.scope_entries.push(index);
                    }
                } else {
                    l.scope_entries.retain(|&e| e != index);
                }
            }
            let cmd = if on {
                format!("scope add {name} {slot}\n")
            } else {
                format!("scope del {name} {slot}\n")
            };
            port.write_all(cmd.as_bytes())
        }
        Command::ScopeClear => {
            live.lock().expect("live state").scope_entries.clear();
            port.write_all(b"scope clear\n")
        }
        Command::Journal(true) => {
            if live.lock().expect("live state").journal_open {
                port.write_all(b"journal on\n")?;
            }
            Ok(())
        }
        Command::Journal(false) => port.write_all(b"journal off\n"),
        // Console input for a `uart_read` block on USB: hex lines of at most `MAX_CHUNK` bytes.
        Command::TextIn(bytes) => {
            for chunk in bytes.chunks(TIN_CHUNK) {
                let hex: String = chunk.iter().map(|b| format!("{b:02x}")).collect();
                port.write_all(format!("tin {hex}\n").as_bytes())?;
            }
            Ok(())
        }
        // Tune commands are correlated with replies by serve; old variable setpoints stay unchanged.
        _ => Ok(()),
    }
}

fn apply_text_sample(line: &str, modules: &[ModuleMap], live: &mut Live) -> bool {
    let mut fields = line.split_ascii_whitespace();
    let (Some(name), Some(slot), Some(word), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    let Ok(slot) = slot.parse::<usize>() else {
        return false;
    };
    let entry = modules
        .iter()
        .find(|m| m.name == name)
        .and_then(|m| m.text_slots.get(slot))
        .copied()
        .flatten();
    let Some(target) = entry
        .filter(|&i| live.observes_text(i))
        .and_then(|i| live.texts.get_mut(i))
    else {
        return false;
    };
    let value = match word {
        "~" => None,
        "-" => Some(String::new()),
        hex if hex.len() <= 256 && hex.len() % 2 == 0 && hex.is_ascii() => {
            let mut bytes = Vec::with_capacity(hex.len() / 2);
            for i in (0..hex.len()).step_by(2) {
                let Ok(b) = u8::from_str_radix(&hex[i..i + 2], 16) else {
                    return false;
                };
                bytes.push(b);
            }
            // A module may truncate a UTF-8 character at its buffer boundary.
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => return false,
    };
    if *target == value {
        return false;
    }
    *target = value;
    true
}

fn set_status(live: &Arc<Mutex<Live>>, connected: bool, status: String) {
    let mut l = live.lock().expect("live state");
    if connected && !l.connected {
        l.tune_epoch = l.tune_epoch.wrapping_add(1);
    }
    l.connected = connected;
    l.status = status;
    if !connected {
        l.module_crcs.clear();
        l.modcaps.clear();
        l.journal_open = false;
        l.journal_lines.clear();
        l.texts.fill(None);
        l.schema_matches = None;
        l.master_id = None;
        l.baud_rate = None;
        l.text_watch = None;
        l.watch_mask = false;
        l.set_observation(None);
        l.stats = None;
        l.uptime_ms = None;
        l.nvs = None;
        l.rate_hz.clear();
        l.master_reset = None;
        l.master_bad_boots = None;
        l.master_trip = None;
        l.master_safe = None;
    }
}

/// Sleeps up to `d`; returns true if the session was asked to stop meanwhile.
fn wait_or_stop(rx: &Receiver<Command>, d: Duration) -> bool {
    match rx.recv_timeout(d) {
        Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => true,
        Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_core::{PortRef, SignalType};

    use crate::table::{Entry, Source};

    #[test]
    fn diagnostic_journal_requires_capability_and_stops_when_closed() {
        let (tx, rx) = mpsc::channel();
        let session = MasterSession {
            live: Arc::new(Mutex::new(Live {
                connected: true,
                ..Live::default()
            })),
            tx,
            thread: None,
        };

        assert!(session.diagnostic_journal(true).is_err());
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
        session.live.lock().unwrap().modcaps.push("journal1".into());
        assert!(session.diagnostic_journal(true).unwrap().is_empty());
        assert!(matches!(rx.try_recv(), Ok(Command::Journal(true))));
        session
            .live
            .lock()
            .unwrap()
            .journal_lines
            .push_back("10 [zigbee] on".into());
        assert_eq!(
            session.diagnostic_journal(true).unwrap(),
            ["10 [zigbee] on"]
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Journal(true))));
        assert!(session.diagnostic_journal(false).unwrap().is_empty());
        assert!(matches!(rx.try_recv(), Ok(Command::Journal(false))));
        assert!(session.diagnostic_journal(false).unwrap().is_empty());
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    }

    fn entry(name: &str, ty: SignalType) -> Entry {
        Entry {
            source: Source::Output(PortRef::new(name, "out")),
            ty,
            storage: name.into(),
            cpp_type: "",
        }
    }

    fn table() -> DebugTable {
        DebugTable {
            entries: vec![entry("a", SignalType::Int), entry("b", SignalType::Float)],
            texts: Vec::new(),
        }
    }

    struct Wire(Vec<u8>);

    impl Transport for Wire {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
        fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            self.0.extend_from_slice(data);
            Ok(())
        }
    }

    #[test]
    fn text_samples_update_only_the_mapped_string_and_preserve_utf8_whitespace() {
        let m = ModuleMap {
            name: "sheet1".into(),
            slots: vec![],
            text_slots: vec![None, Some(0)],
            crc: 0,
            image_crc: None,
            sheet: 1,
        };
        let mut l = Live {
            texts: vec![None],
            ..Default::default()
        };
        let modules = [m];
        assert!(!apply_text_sample("sheet2 1 61", &modules, &mut l));
        assert!(!apply_text_sample("sheet1 0 61", &modules, &mut l));
        assert!(!apply_text_sample("sheet1 1 zz", &modules, &mut l));
        assert!(apply_text_sample("sheet1 1 20d18e0a20", &modules, &mut l));
        assert_eq!(l.texts[0].as_deref(), Some(" \u{44e}\n "));
        assert!(!apply_text_sample("sheet1 1 20d18e0a20", &modules, &mut l));
        assert!(apply_text_sample("sheet1 1 -", &modules, &mut l));
        assert_eq!(l.texts[0].as_deref(), Some(""));
        assert!(apply_text_sample("sheet1 1 ~", &modules, &mut l));
        assert_eq!(l.texts[0], None);
    }

    /// A pending unnamed numeric reply cannot block a separately addressed text sample.
    #[test]
    fn a_missing_numeric_reply_does_not_block_text_polling() {
        struct TextBoard {
            replies: std::collections::VecDeque<Vec<u8>>,
            asked: Vec<String>,
        }
        impl Transport for TextBoard {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if let Some(data) = self.replies.pop_front() {
                    buf[..data.len()].copy_from_slice(&data);
                    Ok(data.len())
                } else {
                    Err(io::Error::other("no next request"))
                }
            }
            fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
                let line = std::str::from_utf8(bytes).unwrap().trim();
                self.asked.push(line.to_owned());
                if line == "list" {
                    self.replies
                        .push_back(b"sheet1 run crc=01020304\ncaps=us,ev,text\nend\n".to_vec());
                } else if line == "text sheet1 0" {
                    self.replies
                        .push_back(b"text sheet1 0 3139322e3136382e342e31\nok\n".to_vec());
                }
                Ok(())
            }
        }
        let mut board = TextBoard {
            replies: Default::default(),
            asked: Vec::new(),
        };
        let modules = [ModuleMap {
            name: "sheet1".into(),
            slots: vec![Some(0)],
            text_slots: vec![Some(0)],
            crc: 0x01020304,
            image_crc: None,
            sheet: 1,
        }];
        let live = Arc::new(Mutex::new(Live {
            texts: vec![None],
            ..Default::default()
        }));
        let (tx, rx) = mpsc::channel();
        let wake = || {
            if live.lock().unwrap().texts[0].is_some() {
                tx.send(Command::Stop).unwrap();
            }
        };
        assert!(serve(
            &table(),
            &modules,
            Instant::now(),
            &mut board,
            &rx,
            &live,
            &wake,
            &mut baud::Speed::new(true)
        )
        .unwrap());
        assert_eq!(
            live.lock().unwrap().texts[0].as_deref(),
            Some("192.168.4.1")
        );
        assert_eq!(
            board.asked.iter().filter(|s| s.starts_with("out ")).count(),
            1
        );
    }

    #[test]
    fn console_input_goes_to_the_master_as_hex_lines() {
        let live = Arc::new(Mutex::new(Live::default()));
        let mut wire = Wire(Vec::new());
        // A long line is cut into lines the master takes, none of them longer than `TIN_CHUNK`.
        let mut bytes = b"hi\r\n".to_vec();
        bytes.extend(std::iter::repeat_n(b'A', TIN_CHUNK));
        send_command(Command::TextIn(bytes), &table(), &[], &mut wire, &live).unwrap();
        let text = String::from_utf8(wire.0).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("tin 68690d0a41"), "{}", lines[0]);
        assert_eq!(lines[0].len(), 4 + 2 * TIN_CHUNK);
        assert_eq!(lines[1], format!("tin {}", "41".repeat(4)));
    }

    #[test]
    fn a_refused_input_line_is_told_in_the_console() {
        let live = Arc::new(Mutex::new(Live::default()));
        let changed = handle_line(
            "err full",
            &table(),
            &[],
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Aux::default(),
            Instant::now(),
            &live,
        );
        assert!(changed);
        assert!(live.lock().unwrap().console[0].contains("Ввод не принят"));
    }

    #[test]
    fn the_modcaps_line_of_list_stays_out_of_the_console() {
        let live = Arc::new(Mutex::new(Live::default()));
        let changed = handle_line(
            "modcaps=flashmod,abi5,aot,restart,rv32imc",
            &table(),
            &[],
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Aux::default(),
            Instant::now(),
            &live,
        );
        assert!(changed);
        let l = live.lock().unwrap();
        assert_eq!(l.console_total, 0);
        assert_eq!(l.modcaps.last().map(String::as_str), Some("rv32imc"));
    }

    #[test]
    fn answer_goes_to_table_entries() {
        let table = table();
        let modules = vec![ModuleMap {
            name: "sheet1".into(),
            slots: vec![Some(1), None, Some(0)],
            text_slots: Vec::new(),
            crc: 5,
            image_crc: None,
            sheet: 1,
        }];
        let live = Arc::new(Mutex::new(Live {
            values: vec![None; 2],
            forced: vec![None; 2],
            history: vec![Vec::new(); 2],
            history_total: vec![0; 2],
            ..Default::default()
        }));
        let mut asked = vec![0];
        let two = format!("out {:08x} 00000000 {:08x}", 1.5f32.to_bits(), 7);
        assert!(handle_line(
            &two,
            &table,
            &modules,
            &mut asked,
            &mut Vec::new(),
            &mut Aux::default(),
            Instant::now(),
            &live
        ));
        let l = live.lock().unwrap();
        assert_eq!(l.values[1], Some(Value::Float(1.5)));
        assert_eq!(l.values[0], Some(Value::Int(7)));
        assert!(asked.is_empty());
    }

    #[test]
    fn pending_snapshot_preserves_numeric_reply_order() {
        let live = Arc::new(Mutex::new(Live::default()));
        let mut asked = vec![0, 1];
        for (line, remaining) in [("err text pending", 2), ("err watch pending", 1)] {
            assert!(!handle_line(
                line,
                &table(),
                &[],
                &mut asked,
                &mut Vec::new(),
                &mut Aux::default(),
                Instant::now(),
                &live
            ));
            assert_eq!(asked.len(), remaining);
        }
        assert_eq!(asked, [1]);
    }

    #[test]
    fn master_id_and_native_parts_are_kept_not_printed() {
        let table = table();
        let live = Arc::new(Mutex::new(Live::default()));
        let line = |text: &str| {
            handle_line(
                text,
                &table,
                &[],
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Aux::default(),
                Instant::now(),
                &live,
            )
        };
        assert!(line("id=00ab12cd34ef5678"));
        assert!(!line("id=00ab12cd34ef5678"), "the same id is not a change");
        assert!(line("native=bmp:2,twice:1"));
        assert!(line("safe=3"));
        let l = live.lock().unwrap();
        assert_eq!(l.master_safe, Some(3));
        assert_eq!(l.master_id.as_deref(), Some("00ab12cd34ef5678"));
        assert_eq!(
            l.master_natives,
            [("bmp".to_owned(), 2), ("twice".to_owned(), 1)]
        );
        assert!(l.console.is_empty(), "{:?}", l.console);
    }

    #[test]
    fn info_answer_gives_nvs_and_stays_out_of_the_console() {
        let table = table();
        let live = Arc::new(Mutex::new(Live::default()));
        let mut aux = Aux::default();
        for text in [
            "master=crab-master-rs 0.1.0",
            "crabmod=1/2 largest=1",
            "a at=0 len=10 gen=1",
            "nvs writes=12 hour=3 used=50 free=450",
            "reset=task_wdt bad=1",
            "end",
        ] {
            handle_line(
                text,
                &table,
                &[],
                &mut Vec::new(),
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        let l = live.lock().unwrap();
        assert_eq!(l.nvs.as_ref().map(|n| (n.writes, n.hour)), Some((12, 3)));
        assert_eq!(l.master_reset.as_deref(), Some("task_wdt"));
        assert_eq!(l.master_bad_boots, Some(1));
        assert!(l.console.is_empty(), "{:?}", l.console);
        assert!(!aux.in_info);
    }

    #[test]
    fn tune_awaits_the_matching_reply_and_rejects_a_closed_or_stale_session() {
        use crate::tune::TuneKind;
        use std::collections::VecDeque;

        struct FakeMaster {
            incoming: VecDeque<Vec<u8>>,
            sent: Arc<Mutex<Vec<String>>>,
        }
        impl Transport for FakeMaster {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let Some(answer) = self.incoming.pop_front() else {
                    thread::sleep(Duration::from_millis(1));
                    return Ok(0);
                };
                let n = answer.len();
                buf[..n].copy_from_slice(&answer);
                Ok(n)
            }

            fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
                let req = core::str::from_utf8(bytes).unwrap().trim();
                if req == "list" {
                    self.incoming.push_back(
                        b"sheet1 run steps=1 crc=00000007\nmodcaps=abi5,tune1\nend\n".to_vec(),
                    );
                } else if let Some(rest) = req.strip_prefix("tune ") {
                    let id = rest
                        .split_ascii_whitespace()
                        .next()
                        .unwrap()
                        .parse::<u32>()
                        .unwrap();
                    self.sent.lock().unwrap().push(req.into());
                    // An unrelated response must not be confused with the success of this write.
                    self.incoming.push_back(
                        format!(
                            "tune {} ok 1 000000ff\ntune {id} ok 1 00000000\n",
                            id.wrapping_add(1)
                        )
                        .into_bytes(),
                    );
                }
                Ok(())
            }
        }

        let sent = Arc::new(Mutex::new(Vec::new()));
        let fake_sent = sent.clone();
        let session = MasterSession::start(
            DebugTable::default(),
            vec![ModuleMap {
                name: "sheet1".into(),
                slots: Vec::new(),
                text_slots: Vec::new(),
                crc: 5,
                image_crc: Some(7),
                sheet: 1,
            }],
            Box::new(move || {
                Ok(Box::new(FakeMaster {
                    incoming: VecDeque::new(),
                    sent: fake_sent.clone(),
                }))
            }),
            || {},
        );
        let until = Instant::now() + Duration::from_secs(1);
        let epoch = loop {
            if let Ok(epoch) = session.tune_epoch() {
                break epoch;
            }
            assert!(Instant::now() < until, "mock board did not connect");
            thread::sleep(Duration::from_millis(1));
        };
        assert!(session
            .tune(epoch.wrapping_add(1), "sheet1".into(), 2, TuneAction::Get)
            .is_err());
        let found = session
            .tune(
                epoch,
                "sheet1".into(),
                2,
                TuneAction::Set(TuneKind::Float, Value::Float(0.0)),
            )
            .unwrap();
        assert_eq!(found.override_word, Some(0));
        session.disable_tuning();
        assert!(session
            .tune(epoch, "sheet1".into(), 2, TuneAction::Reset)
            .is_err());
        let requests = sent.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].ends_with(" sheet1 00000007 2 f 0e0"));
    }

    #[test]
    fn missing_module_is_reported() {
        let table = table();
        let modules = vec![ModuleMap {
            name: "sheet1".into(),
            slots: vec![Some(0)],
            text_slots: Vec::new(),
            crc: 5,
            image_crc: None,
            sheet: 1,
        }];
        let live = Arc::new(Mutex::new(Live::default()));
        let mut asked = vec![0];
        handle_line(
            "err no such module",
            &table,
            &modules,
            &mut asked,
            &mut Vec::new(),
            &mut Aux::default(),
            Instant::now(),
            &live,
        );
        let l = live.lock().unwrap();
        assert!(l.status.contains("sheet1"));
    }

    #[test]
    fn list_compares_module_crc() {
        let table = table();
        let modules = vec![ModuleMap {
            name: "sheet1".into(),
            slots: vec![Some(0)],
            text_slots: Vec::new(),
            crc: 0xabc,
            image_crc: None,
            sheet: 1,
        }];
        let live = Arc::new(Mutex::new(Live::default()));
        let run = |crc: &str| {
            let mut running = Vec::new();
            let mut asked = Vec::new();
            for line in [
                format!("sheet1 run steps=1 restarts=0 out0=0 crc={crc}"),
                "end".into(),
            ] {
                handle_line(
                    &line,
                    &table,
                    &modules,
                    &mut asked,
                    &mut running,
                    &mut Aux::default(),
                    Instant::now(),
                    &live,
                );
            }
            live.lock().unwrap().schema_matches
        };
        assert_eq!(run("00000abc"), Some(true));
        assert_eq!(run("00000001"), Some(false));
        assert!(live.lock().unwrap().status.contains("00000001"));
    }

    #[test]
    fn list_accepts_image_crc() {
        let table = table();
        let modules = vec![ModuleMap {
            name: "sheet1".into(),
            slots: vec![Some(0)],
            text_slots: Vec::new(),
            crc: 0xabc,
            image_crc: Some(0xdef),
            sheet: 1,
        }];
        let live = Arc::new(Mutex::new(Live::default()));
        let run = |crc: &str| {
            let mut running = Vec::new();
            let mut asked = Vec::new();
            for line in [
                format!("sheet1 run steps=1 restarts=0 out0=0 crc={crc}"),
                "end".into(),
            ] {
                handle_line(
                    &line,
                    &table,
                    &modules,
                    &mut asked,
                    &mut running,
                    &mut Aux::default(),
                    Instant::now(),
                    &live,
                );
            }
            live.lock().unwrap().schema_matches
        };
        assert_eq!(run("00000def"), Some(true));
        assert_eq!(run("00000abc"), Some(true));
        assert_eq!(run("00000001"), Some(false));
    }

    fn bool_table() -> DebugTable {
        DebugTable {
            entries: vec![entry("led", SignalType::Bool), entry("n", SignalType::Int)],
            texts: Vec::new(),
        }
    }

    fn bool_module() -> Vec<ModuleMap> {
        vec![ModuleMap {
            name: "sheet1".into(),
            slots: vec![Some(0), Some(1)],
            text_slots: Vec::new(),
            crc: 5,
            image_crc: None,
            sheet: 1,
        }]
    }

    fn bool_live() -> Arc<Mutex<Live>> {
        Arc::new(Mutex::new(Live {
            values: vec![None; 2],
            forced: vec![None; 2],
            history: vec![Vec::new(); 2],
            history_total: vec![0; 2],
            ..Default::default()
        }))
    }

    #[test]
    fn visible_outputs_keep_exact_and_rate_subscriptions_separate() {
        let mut table = bool_table();
        let mut modules = bool_module();
        for i in 2..7 {
            table.entries.push(entry(&format!("n{i}"), SignalType::Int));
            modules[0].slots.push(Some(i));
        }
        let live = bool_live();
        {
            let mut l = live.lock().unwrap();
            l.scope = true;
            l.scope_mask = true;
            l.schema_matches = Some(true);
        }
        let mut wire = Wire(Vec::new());
        send_command(
            Command::Visible {
                precise: vec![2, 3],
                rate: (0..7).collect(),
            },
            &table,
            &modules,
            &mut wire,
            &live,
        )
        .unwrap();
        assert_eq!(wire.0, b"scope mask sheet1 c 1\n");
        wire.0.clear();
        send_command(
            Command::Visible {
                precise: vec![],
                rate: vec![],
            },
            &table,
            &modules,
            &mut wire,
            &live,
        )
        .unwrap();
        assert_eq!(wire.0, b"scope mask sheet1 0 0\n");
        live.lock().unwrap().scope_mask = false;
        send_command(
            Command::Visible {
                precise: vec![6],
                rate: vec![0],
            },
            &table,
            &modules,
            &mut wire,
            &live,
        )
        .unwrap();
        assert!(live.lock().unwrap().scope_entries.is_empty());
    }

    #[test]
    fn sparse_observe_sends_crc_bound_mask_and_clears_omitted_values() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        {
            let mut l = live.lock().unwrap();
            l.watch_mask = true;
            l.schema_matches = Some(true);
            l.module_crcs.insert(modules[0].name.clone(), 0xabcdef12);
            l.values[0] = Some(Value::Bool(true));
            l.values[1] = Some(Value::Bool(false));
            l.history[1].push((1.0, 0.0));
            l.rate_hz.insert(1, 100);
        }
        let mut wire = Wire(Vec::new());
        send_command(
            Command::Observe(Some(Observation {
                numbers: vec![0],
                texts: vec![],
            })),
            &table,
            &modules,
            &mut wire,
            &live,
        )
        .unwrap();
        assert_eq!(
            wire.0,
            format!("watch mask {} abcdef12 1 0\n", modules[0].name).as_bytes()
        );
        {
            let l = live.lock().unwrap();
            assert!(l.observes(0) && !l.observes(1));
            assert_eq!(l.values[0], Some(Value::Bool(true)));
            assert_eq!(l.values[1], None);
            assert!(l.history[1].is_empty());
            assert!(!l.rate_hz.contains_key(&1));
        }
        wire.0.clear();
        send_command(Command::Observe(None), &table, &modules, &mut wire, &live).unwrap();
        assert_eq!(
            wire.0,
            format!(
                "watch mask {} abcdef12 {:x} ffffffff\n",
                modules[0].name,
                u128::MAX
            )
            .as_bytes()
        );
        assert!(live.lock().unwrap().observes(1));
    }

    #[test]
    fn panel_force_cannot_cross_usb_sessions() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut wire = Wire(Vec::new());
        let send = |wire: &mut Wire| {
            send_command(
                Command::PanelForce {
                    epoch: 5,
                    index: 0,
                    value: Value::Bool(true),
                },
                &table,
                &modules,
                wire,
                &live,
            )
            .unwrap()
        };
        {
            let mut l = live.lock().unwrap();
            l.connected = true;
            l.tune_epoch = 5;
            l.schema_matches = Some(false);
        }
        send(&mut wire);
        live.lock().unwrap().schema_matches = Some(true);
        send(&mut wire);
        live.lock().unwrap().tune_epoch += 1;
        send(&mut wire);
        assert_eq!(wire.0, b"force sheet1 0 i 1\n");
    }

    #[test]
    fn boolean_force_release_uses_module_slot_and_consistent_live_state() {
        let mut table = bool_table();
        table.entries[0].source = Source::Var("flag".into());
        let mut modules = bool_module();
        modules[0].slots = vec![None, Some(1), Some(0)];
        let live = bool_live();
        let mut wire = Wire(Vec::new());
        for value in [Some(Value::Bool(true)), Some(Value::Bool(false)), None] {
            send_command(
                Command::Force { index: 0, value },
                &table,
                &modules,
                &mut wire,
                &live,
            )
            .unwrap();
            assert_eq!(live.lock().unwrap().forced[0], value);
        }
        assert_eq!(
            wire.0,
            b"force sheet1 2 i 1\nforce sheet1 2 i 0\nunforce sheet1 2\n"
        );
    }

    #[test]
    fn events_draw_a_square_wave_at_board_time() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        let mut line = |text: &str| {
            handle_line(
                text,
                &table,
                &modules,
                &mut vec![0],
                &mut Vec::new(),
                &mut aux,
                Instant::now() - Duration::from_secs(10),
                &live,
            )
        };
        assert!(!line("caps=ev,us"));
        // Board clock 1000 ms now; changes 900 (on), 800 (off earlier), 700 ... in order.
        assert!(line("ev sheet1 1000 0 0:1:700 0:0:800 0:1:900 1:1:950"));
        let l = live.lock().unwrap();
        let h = &l.history[0];
        // Every change is an upright edge: two points at the same time.
        let edges: Vec<(f64, f64)> = h
            .iter()
            .copied()
            .filter(|p| p.0 < h.last().unwrap().0)
            .collect();
        let levels: Vec<f64> = edges.iter().map(|p| p.1).collect();
        assert_eq!(levels, [1.0, 1.0, 0.0, 0.0, 1.0]);
        let times: Vec<f64> = edges.iter().map(|p| p.0).collect();
        assert!(
            (times[2] - times[1]).abs() < 1e-9,
            "edge is vertical: {times:?}"
        );
        assert!(
            ((times[3] - times[0]) - 0.2).abs() < 1e-6,
            "700 -> 900 ms: {times:?}"
        );
        // The chart goes on to the time of the line.
        assert_eq!(h.last().unwrap().1, 1.0);
        assert_eq!(l.values[0], Some(Value::Bool(true)));
        // Int slots are not events.
        assert!(l.history[1].is_empty());
    }

    #[test]
    fn board_time_anchors_ev_clock_against_receive_jitter() {
        let mut aux = Aux::default();
        let t0 = board_time(&mut aux, 1000, 1.000);
        // Packet arrives 80 ms late on the PC, but board advanced exactly 500 ms.
        let t1 = board_time(&mut aux, 1500, 1.580);
        // Next packet arrives on time: board advanced another 500 ms.
        let t2 = board_time(&mut aux, 2000, 2.000);
        assert!((t1 - t0 - 0.5).abs() < 1e-9);
        assert!((t2 - t1 - 0.5).abs() < 1e-9);
        // Board reboot / backward jump re-anchors to t_rx.
        let t3 = board_time(&mut aux, 100, 2.250);
        assert!((t3 - 2.250).abs() < 1e-9);
    }

    #[test]
    fn one_hz_rate_does_not_spike_between_polls() {
        for period in [200u32, 40] {
            let (table, modules, live) = (bool_table(), bool_module(), bool_live());
            let mut aux = Aux::default();
            let mut l = live.lock().unwrap();
            for ms in (0..=3000).step_by(period as usize) {
                let count = ms / 1000;
                let line = format!("sheet1 {ms} {ms} 0:{count}");
                apply_rates(&line, &table, &modules, &mut aux, &mut l);
                assert!(l.rate_hz.is_empty(), "poll {period} ms at {ms} ms");
            }
        }
    }

    #[test]
    fn fast_polling_still_detects_a_ten_hz_train() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        let mut l = live.lock().unwrap();
        for ms in (0..=1000).step_by(40) {
            let line = format!("sheet1 {ms} {ms} 0:{}", ms / 100);
            apply_rates(&line, &table, &modules, &mut aux, &mut l);
            if ms >= 200 {
                assert_eq!(l.rate_hz.get(&0), Some(&10));
            }
        }
    }

    #[test]
    fn rate_from_cumulative_rises_is_independent_of_scope() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        let mut l = live.lock().unwrap();
        assert!(!apply_rates(
            "sheet1 1000 1000 0:10 1:3",
            &table,
            &modules,
            &mut aux,
            &mut l
        ));
        assert!(apply_rates(
            "sheet1 1150 1150 0:25 1:8",
            &table,
            &modules,
            &mut aux,
            &mut l
        ));
        assert_eq!(l.rate_hz.get(&0), Some(&100));
        assert!(!l.rate_hz.contains_key(&1), "numeric slot must not show Hz");
        assert!(!apply_rates(
            "sheet1 1300 1300 0:25",
            &table,
            &modules,
            &mut aux,
            &mut l
        ));
        assert!(l.rate_hz.contains_key(&0));
        assert!(apply_rates(
            "sheet1 2150 2150 0:25",
            &table,
            &modules,
            &mut aux,
            &mut l
        ));
        assert!(l.rate_hz.is_empty());
    }

    #[test]
    fn five_hz_does_not_switch_back_to_boolean_on_window_boundary() {
        for offset in [0, 37, 89, 173] {
            let mut w = RateWindow::default();
            let mut hz = None;
            let mut ms = offset;
            for n in 0..200 {
                ms += [31, 47, 89, 53, 211, 61][n % 6];
                hz = w.observe(ms, ms, ms / 200, hz);
                if ms > 2500 {
                    assert_eq!(hz, Some(5), "offset={offset}, ms={ms}");
                }
            }
            assert_eq!(w.observe(ms + 250, ms + 250, ms / 200, hz), Some(5));
            assert_eq!(w.observe(ms + 1000, ms + 1000, ms / 200, hz), None);
        }
    }

    #[test]
    fn rate_restarts_after_watch_lease_even_if_count_did_not_decrease() {
        let mut w = RateWindow::default();
        w.observe(10, 10, 0, None);
        assert_eq!(w.observe(2010, 2010, 1, Some(50)), None);
        assert_eq!(w.points.len(), 1);
    }

    #[test]
    fn irregular_rate_polls_are_stable_and_short_gap_does_not_clear_frequency() {
        let mut w = RateWindow::default();
        let mut hz = None;
        let mut ms = 0;
        for n in 0..100 {
            ms += [21, 57, 83, 34, 109][n % 5];
            hz = w.observe(ms, ms, ms / 20, hz);
            if ms > 1200 {
                assert!((49..=51).contains(&hz.unwrap()), "{ms}: {hz:?}");
            }
        }
        let count = ms / 20;
        assert_eq!(w.observe(ms + 200, ms + 200, count, hz), hz);
        assert_eq!(w.observe(ms + 1000, ms + 1000, count, hz), None);
    }

    #[test]
    fn scope_samples_record_numeric_triangle_at_board_time() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        aux.scope = true;
        // Int slot 1 ramps 10 -> 11 -> 12 at 10 ms intervals.
        let started = Instant::now() - Duration::from_secs(1);
        assert!(handle_line(
            "scope 1020 0 sheet1:1:a:1000 sheet1:1:b:1010 sheet1:1:c:1020",
            &table,
            &modules,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut aux,
            started,
            &live,
        ));
        let l = live.lock().unwrap();
        let h = &l.history[1];
        assert_eq!(h.len(), 3);
        assert_eq!(
            h.iter().map(|p| p.1).collect::<Vec<_>>(),
            [10.0, 11.0, 12.0]
        );
        assert!(((h[1].0 - h[0].0) - 0.010).abs() < 1e-6);
        assert!(((h[2].0 - h[1].0) - 0.010).abs() < 1e-6);
        assert_eq!(l.values[1], Some(Value::Int(12)));
    }

    #[test]
    fn sample_does_not_repeat_what_events_told() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux {
            events: true,
            ..Aux::default()
        };
        let mut asked = Vec::new();
        for text in [
            "out 00000001 00000005",
            "out 00000001 00000005",
            "out 00000000 00000005",
        ] {
            asked.push(0);
            handle_line(
                text,
                &table,
                &modules,
                &mut asked,
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        let l = live.lock().unwrap();
        // First sample starts the line, the repeat is skipped, the mismatch (lost event) is kept.
        assert_eq!(
            l.history[0].iter().map(|p| p.1).collect::<Vec<_>>(),
            [1.0, 0.0]
        );
        // Numbers are always sampled.
        assert_eq!(l.history[1].len(), 3);
    }

    #[test]
    fn list_gives_cycle_statistics() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        let mut feed = |lines: &[&str]| {
            for text in lines {
                handle_line(
                    text,
                    &table,
                    &modules,
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut aux,
                    Instant::now(),
                    &live,
                );
            }
        };
        let crc = format!("{:08x}", 5);
        feed(&[
            &format!("sheet1 run steps=100 restarts=0 out0=0 us=300/900/12000/30000 crc={crc}"),
            "free=123456 largest=100000",
            "cycle period=1000 steps=500 gap=1180 over=2 late50=7 late100=3 future=1",
            "end",
        ]);
        let first = live.lock().unwrap().stats.clone().unwrap();
        assert_eq!(
            first.cycle,
            Some(crate::protocol::CycleStats {
                period_us: 1000,
                steps: 500,
                gap_us: 1180,
                over: 2,
                late50: 7,
                late100: 3,
            })
        );
        assert_eq!(first.last_us, 300);
        assert_eq!(first.max_us, 900);
        assert_eq!(first.period_max_us, 12000);
        assert_eq!(first.free_heap, 123_456);
        assert_eq!(first.sheets.len(), 1);
        assert_eq!(first.sheets[0].sheet, 1);
        feed(&[
            &format!("sheet1 run steps=150 restarts=0 out0=0 us=200/900/12000/40000 crc={crc}"),
            "end",
        ]);
        assert_eq!(first.memory, None);
        let second = live.lock().unwrap().stats.clone().unwrap();
        // 50 steps took 10000 us: 200 us each.
        assert_eq!(second.avg_us, 200);
        assert!(second.cycles > 0);
    }

    #[test]
    fn board_uptime_is_optional_64_bit_and_independent_of_module_rows() {
        let (table, live) = (bool_table(), bool_live());
        let mut aux = Aux::default();
        let mut feed = |lines: &[&str]| {
            for text in lines {
                handle_line(
                    text,
                    &table,
                    &[],
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut aux,
                    Instant::now(),
                    &live,
                );
            }
            let l = live.lock().unwrap();
            assert!(l.stats.is_none(), "no modules were reported");
            assert!(
                l.console.is_empty(),
                "uptime is telemetry, not console text"
            );
            l.uptime_ms
        };
        // Incomplete replies and nested info do not publish a new uptime.
        assert_eq!(
            feed(&["free=50000 largest=31000 min=42000 uptime_ms=8640012345"]),
            None
        );
        assert_eq!(feed(&["master=crab-master-rs 2.5.7", "end"]), None);
        assert_eq!(feed(&["end"]), Some(8_640_012_345));
        // Real zero after a reset is not an absent field.
        assert_eq!(feed(&["free=100 uptime_ms=0", "end"]), Some(0));
        assert_eq!(feed(&["free=100 uptime_ms=bad", "end"]), None);
        assert_eq!(feed(&["free=100 uptime_ms=-1", "end"]), None);
        assert_eq!(
            feed(&["free=100 uptime_ms=18446744073709551616", "end"]),
            None
        );
        assert_eq!(feed(&["free=100 uptime_ms=25", "end"]), Some(25));
        assert_eq!(feed(&["free=100 largest=50 min=75", "end"]), None);
        assert_eq!(feed(&["free=100 uptime_ms=42", "end"]), Some(42));
        set_status(&live, false, "link disconnected".into());
        assert_eq!(live.lock().unwrap().uptime_ms, None);
    }

    #[test]
    fn list_gives_heap_stacks_and_module_memory() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        let crc = format!("{:08x}", 5);
        for text in [
            format!("sheet1 run steps=1 restarts=0 out0=0 qlost=0 mem=4096 code=9216 wasm=5120 mode=aot crc={crc}"),
            "free=50000 largest=31000 min=42000".to_owned(),
            "stack=loop:5000,hardware:1200,sheet1:2300".to_owned(),
            "end".to_owned(),
        ] {
            handle_line(
                &text,
                &table,
                &modules,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        let stats = live.lock().unwrap().stats.clone().unwrap();
        assert_eq!(stats.free_heap, 50_000);
        let m = stats.memory.unwrap();
        assert_eq!((m.largest, m.min_free), (31_000, 42_000));
        assert_eq!(m.stacks[1], ("hardware".to_owned(), 1200));
        assert_eq!(m.stacks.len(), 3);
        assert_eq!(
            m.modules,
            vec![ModuleMemory {
                name: "sheet1".into(),
                mem: 4096,
                code: 9216,
                wasm: 5120,
                accelerated: Some(true),
            }]
        );
    }

    #[test]
    fn module_mode_comes_from_the_list_line() {
        let mode = |head: &str| {
            parse_module_stat("s", head)
                .memory
                .and_then(|m| m.accelerated)
        };
        assert_eq!(mode("s run mem=1 code=2 wasm=3 mode=aot"), Some(true));
        assert_eq!(mode("s run mem=1 code=2 wasm=3 mode=interp"), Some(false));
        // The C++ master does not tell the mode.
        assert_eq!(mode("s run mem=1 code=2 wasm=3"), None);
    }

    #[test]
    fn older_master_without_times_still_reports_cycles() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        for text in ["sheet1 run steps=10 restarts=0 out0=0 crc=00000005", "end"] {
            handle_line(
                text,
                &table,
                &modules,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        let stats = live.lock().unwrap().stats.clone().unwrap();
        assert_eq!(stats.max_us, 0);
        assert!(!aux.events, "no events without caps");
    }

    #[test]
    fn lost_bus_messages_of_all_modules_are_summed() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        for text in [
            "sheet1 run steps=10 restarts=0 out0=0 us=1/2/3/4 qlost=3 crc=00000005",
            "bot run steps=10 restarts=0 out0=0 qlost=4 crc=00000006",
            "end",
        ] {
            handle_line(
                text,
                &table,
                &modules,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        assert_eq!(live.lock().unwrap().stats.clone().unwrap().bus_lost, 7);
    }

    #[test]
    fn a_flat_signal_stays_two_points() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        for _ in 0..50 {
            handle_line(
                "ev sheet1 1000 0 0:1:900",
                &table,
                &modules,
                &mut vec![0],
                &mut Vec::new(),
                &mut aux,
                Instant::now() - Duration::from_secs(5),
                &live,
            );
            handle_line(
                "ev sheet1 1100 0",
                &table,
                &modules,
                &mut vec![0],
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        // Repeated polls without changes only move the end of the last segment.
        assert!(live.lock().unwrap().history[0].len() < 210);
    }

    #[test]
    fn safe_mode_reports_reason_without_false_missing_module_error() {
        let (table, modules, live) = (bool_table(), bool_module(), bool_live());
        let mut aux = Aux::default();
        for text in [
            "master=crab-master-rs 2.5.7",
            "reset=panic bad=3 trip=scan:200",
            "end",
        ] {
            handle_line(
                text,
                &table,
                &modules,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        let mut running = Vec::new();
        for text in [
            "sheet1 stop steps=0 restarts=0 out0=00000000 crc=00000005",
            "safe=3",
            "end",
        ] {
            handle_line(
                text,
                &table,
                &modules,
                &mut Vec::new(),
                &mut running,
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        {
            let l = live.lock().unwrap();
            assert_eq!(l.master_reset.as_deref(), Some("panic"));
            assert_eq!(l.master_trip.as_deref(), Some("scan:200"));
            assert_eq!(l.master_safe, Some(3));
            assert!(l.status.contains("Безопасный режим"), "{}", l.status);
            assert!(l.status.contains("сторож шага 200 мс"), "{}", l.status);
        }
        let mut asked = vec![0];
        assert!(!handle_line(
            "err no such module",
            &table,
            &modules,
            &mut asked,
            &mut running,
            &mut aux,
            Instant::now(),
            &live,
        ));
        assert!(asked.is_empty());
        assert!(live.lock().unwrap().status.contains("Безопасный режим"));

        // A subsequent `list` without `safe=` clears safe mode.
        for text in ["sheet1 run steps=1 crc=00000005", "end"] {
            handle_line(
                text,
                &table,
                &modules,
                &mut Vec::new(),
                &mut running,
                &mut aux,
                Instant::now(),
                &live,
            );
        }
        let l = live.lock().unwrap();
        assert_eq!(l.master_safe, None);
        assert!(l.status.is_empty(), "{}", l.status);
    }
}
