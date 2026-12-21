//! Simulation of the open schema on this computer (contract `specs/tauri-ui/sim-api.md`): the
//! schema runs in `crab-sim` on its own thread, commands reach it through a channel and the values
//! come back as the `sim` event. Same rules as the egui editor (`crab-editor/src/simview.rs`).

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crab_core::{Library, ParamValue, Project, SignalType};
use crab_sim::{BenchInput, Computed, Simulation};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Event with the values of the simulation.
pub const SIM_EVENT: &str = "sim";
/// Simulated time of one scan.
const SCAN_MS: u32 = 10;
/// Scans per wake-up at most, so a high speed cannot stall the thread.
const MAX_SCANS: u32 = 500;
/// Longest sleep of the thread: commands wait at most this long.
const TICK: Duration = Duration::from_millis(5);
/// How often the values are sent to the window: about 30 frames a second, as in the egui editor
/// (10 frames hid fast-changing signals).
const FRAME_EVERY: Duration = Duration::from_millis(33);
/// Shortest gap between frames after hand-set values.
const FRAME_MIN_GAP: Duration = Duration::from_millis(30);
/// How often the block modules are checked for changes.
const RELOAD_POLL: Duration = Duration::from_millis(500);
/// Lines of messages kept.
const NOTE_LINES: usize = 50;
/// Flips of a bool output kept for the rate.
const FLIP_RING: usize = 16;
/// The rate looks back this many frames of simulated time.
const FLIP_WINDOW_FRAMES: f64 = 8.0;
/// Flips in the window that make a signal fast: slower ones the frames show as they are.
const FLIP_MIN: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimFrame {
    pub running: bool,
    pub time_ms: u64,
    pub speed: f64,
    pub notes: Vec<String>,
    /// Outputs by `"block.port"`.
    pub ports: BTreeMap<String, SimPort>,
}

/// Value of an output and how it is set by hand.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimPort {
    pub value: Value,
    /// `None` — the output is read-only.
    #[serde(flatten)]
    pub edit: Option<Edit>,
    /// A bool output that flips faster than the frames can show: about this many hertz.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hz: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forced: bool,
}

/// Recent flips of a bool output, in simulated milliseconds; a fixed ring, nothing allocated.
#[derive(Debug, Clone, Default)]
struct Flips {
    last: Option<bool>,
    times: [u64; FLIP_RING],
    head: usize,
    len: usize,
}

impl Flips {
    /// Notes the value after a scan; the first value seen is not a flip.
    fn observe(&mut self, value: bool, time_ms: u64) {
        if self.last == Some(!value) {
            self.times[self.head] = time_ms;
            self.head = (self.head + 1) % FLIP_RING;
            self.len = (self.len + 1).min(FLIP_RING);
        }
        self.last = Some(value);
    }

    /// The rate of the flips in `(now - window, now]`, when there are enough of them; two flips
    /// make one period.
    fn hz(&self, now_ms: u64, window_ms: u64) -> Option<u32> {
        let mut n = 0usize;
        let (mut oldest, mut newest) = (u64::MAX, 0);
        for &t in &self.times[..self.len] {
            if t + window_ms > now_ms {
                n += 1;
                oldest = oldest.min(t);
                newest = newest.max(t);
            }
        }
        if n < FLIP_MIN || newest <= oldest {
            return None;
        }
        let hz = ((n - 1) as f64 * 500.0 / (newest - oldest) as f64).round() as u32;
        Some(hz.max(1))
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Edit {
    /// `"bool"`, `"number"` or `"text"`.
    pub edit: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub int: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Run,
    Pause,
    Step,
    Reset,
}

enum Cmd {
    Control(Action, u32),
    Speed(f64),
    Set(String, Value, Sender<Result<(), String>>),
    Sync(Box<Project>),
    Stop,
}

/// The running simulation; dropping it stops the thread.
pub struct SimHandle {
    tx: Sender<Cmd>,
}

impl Drop for SimHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

impl SimHandle {
    /// Builds the simulation of the project on a new thread; the first frame comes back, or the
    /// error of the build. Subsequent frames are delivered through `emit`.
    pub fn start(
        project: Project,
        lib: Library,
        emit: impl Fn(SimFrame) + Send + 'static,
    ) -> Result<(Self, SimFrame), String> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::Builder::new()
            .name("crab-sim".to_owned())
            .spawn(move || match Runner::new(project, lib) {
                Ok(mut runner) => {
                    let _ = ready_tx.send(Ok(runner.frame()));
                    runner.run(&emit, &rx);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| format!("симуляция не запущена: {e}"))?;
        let frame = ready_rx
            .recv()
            .map_err(|_| "симуляция остановилась при запуске".to_owned())??;
        Ok((Self { tx }, frame))
    }

    fn send(&self, cmd: Cmd) -> Result<(), String> {
        self.tx
            .send(cmd)
            .map_err(|_| "симуляция остановлена".to_owned())
    }

    pub fn control(&self, action: Action, step_ms: Option<u32>) -> Result<(), String> {
        self.send(Cmd::Control(
            action,
            step_ms.unwrap_or(100).clamp(1, 60_000),
        ))
    }

    pub fn speed(&self, speed: f64) -> Result<(), String> {
        if !(speed.is_finite() && (0.01..=1000.0).contains(&speed)) {
            return Err(format!("скорость {speed} вне 0.01…1000"));
        }
        self.send(Cmd::Speed(speed))
    }

    /// Sets a hand-driven output; waits for the answer, so a wrong port is reported.
    pub fn set(&self, port: String, value: Value) -> Result<(), String> {
        let (reply, answer) = mpsc::channel();
        self.send(Cmd::Set(port, value, reply))?;
        answer
            .recv()
            .map_err(|_| "симуляция остановлена".to_owned())?
    }

    pub fn sync(&self, project: Project) -> Result<(), String> {
        self.send(Cmd::Sync(Box::new(project)))
    }
}

fn build(project: &Project, lib: &Library) -> Result<Simulation, String> {
    Simulation::for_project(&project.without_disabled(), lib)
}

/// Outputs of the blocks of the project, `(block, port)`.
fn output_ports(project: &Project, lib: &Library) -> Vec<(String, String)> {
    let logic = &project.logic;
    logic
        .blocks
        .iter()
        .filter_map(|b| lib.resolve(logic, b).map(|lb| (b, lb)))
        .flat_map(|(b, lb)| {
            lb.def
                .active_outputs(&b.params)
                .map(|p| (b.id.clone(), p.name.clone()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A flip ring for each bool output of `ports`.
fn flips_of(sim: &Simulation, ports: &[(String, String)]) -> Vec<Option<Flips>> {
    ports
        .iter()
        .map(|(block, port)| {
            (sim.output_type(block, port) == Some(SignalType::Bool)).then(Flips::default)
        })
        .collect()
}

struct Runner {
    sim: Simulation,
    project: Project,
    lib: Library,
    ports: Vec<(String, String)>,
    /// Flips of the bool outputs, by the index of `ports`; `None` for other outputs.
    flips: Vec<Option<Flips>>,
    running: bool,
    speed: f64,
    /// Simulated time not yet played, ms.
    pending_ms: f64,
    notes: Vec<String>,
}

impl Runner {
    fn new(project: Project, lib: Library) -> Result<Self, String> {
        let sim = build(&project, &lib)?;
        let ports = output_ports(&project, &lib);
        Ok(Self {
            notes: sim.notes.clone(),
            flips: flips_of(&sim, &ports),
            ports,
            sim,
            project,
            lib,
            running: true,
            speed: 1.0,
            pending_ms: 0.0,
        })
    }

    /// Notes the bool outputs after a scan or a hand-set value.
    fn track(&mut self) {
        let time = self.sim.time_ms();
        for ((block, port), flips) in self.ports.iter().zip(&mut self.flips) {
            if let Some(flips) = flips {
                if let Some(v) = self.sim.output(block, port) {
                    flips.observe(v != 0.0, time);
                }
            }
        }
    }

    /// Simulated time the rate looks back over: a few frames at the current speed.
    fn flip_window_ms(&self) -> u64 {
        (FRAME_EVERY.as_secs_f64() * 1000.0 * self.speed * FLIP_WINDOW_FRAMES)
            .round()
            .max(1.0) as u64
    }

    fn note(&mut self, text: String) {
        self.notes.push(text);
        if self.notes.len() > NOTE_LINES {
            self.notes.drain(..self.notes.len() - NOTE_LINES);
        }
    }

    /// The loop of the thread. Frames go out on a fixed schedule: waiting on the channel follows
    /// the coarse Windows timer (~15.6 ms steps) and made frames come 31 or 47 ms apart, which
    /// showed fast signals as stutter. `thread::sleep` uses the high-resolution timer instead.
    fn run(&mut self, emit: &(impl Fn(SimFrame) + Send), rx: &Receiver<Cmd>) {
        let start = Instant::now();
        let mut last_tick = start;
        let mut next_frame = start + FRAME_EVERY;
        let mut last_frame = start;
        let mut last_reload = start;
        // A command was handled: its frame goes out soon, not on the regular beat.
        let mut changed = false;
        loop {
            // Quick clicks queue several commands: all of them are handled before the scans.
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => return,
                    Ok(cmd) => {
                        self.handle(cmd);
                        changed = true;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if last_reload.elapsed() >= RELOAD_POLL {
                last_reload = Instant::now();
                for line in self.sim.reload_changed() {
                    self.note(line);
                }
            }
            let now = Instant::now();
            self.play(now - last_tick);
            last_tick = now;
            // Frames after commands are spaced out too, so fast clicking cannot flood the window.
            let due = now >= next_frame;
            if due || (changed && now - last_frame >= FRAME_MIN_GAP) {
                last_frame = now;
                changed = false;
                emit(self.frame());
                if due {
                    next_frame += FRAME_EVERY;
                    // Behind by more than a frame (a slow scan): restart the beat, do not burst.
                    if next_frame <= now {
                        next_frame = now + FRAME_EVERY;
                    }
                }
            }
            let wait = next_frame
                .saturating_duration_since(Instant::now())
                .min(TICK);
            thread::sleep(wait.max(Duration::from_millis(1)));
        }
    }

    /// Plays the time that passed; time the thread could not play is dropped, not piled up.
    fn play(&mut self, dt: Duration) {
        if !self.running {
            return;
        }
        self.pending_ms += dt.as_secs_f64() * 1000.0 * self.speed;
        let mut scans = 0;
        while self.pending_ms >= f64::from(SCAN_MS) && scans < MAX_SCANS {
            self.pending_ms -= f64::from(SCAN_MS);
            scans += 1;
            if let Err(e) = self.sim.step(SCAN_MS) {
                self.running = false;
                self.note(e);
                break;
            }
            self.track();
        }
        self.pending_ms = self.pending_ms.min(f64::from(SCAN_MS));
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Control(Action::Run, _) => self.running = true,
            Cmd::Control(Action::Pause, _) => self.running = false,
            Cmd::Control(Action::Step, ms) => {
                self.running = false;
                match self.sim.step(ms) {
                    Ok(()) => self.track(),
                    Err(e) => self.note(e),
                }
            }
            Cmd::Control(Action::Reset, _) => {
                if let Err(e) = self.sim.reset() {
                    self.note(e);
                }
                self.pending_ms = 0.0;
                self.flips.iter_mut().flatten().for_each(Flips::clear);
            }
            Cmd::Speed(speed) => self.speed = speed,
            Cmd::Set(port, value, reply) => {
                let result = self.set(&port, &value);
                if result.is_ok() {
                    self.track();
                }
                let _ = reply.send(result);
            }
            Cmd::Sync(project) => self.follow(*project),
            Cmd::Stop => {}
        }
    }

    /// Rebuilds after the schema changed; hand-set values, variables and the bench stay.
    fn follow(&mut self, project: Project) {
        if project == self.project {
            return;
        }
        match build(&project, &self.lib) {
            Ok(mut sim) => {
                for (block, port, value) in self.sim.manual_outputs() {
                    sim.set_output(&block, &port, value);
                }
                for (block, port, text) in self.sim.manual_texts() {
                    sim.set_output_text(&block, &port, &text);
                }
                sim.keep_vars(&self.sim);
                sim.keep_bench(&self.sim);
                self.notes = sim.notes.clone();
                self.ports = output_ports(&project, &self.lib);
                self.flips = flips_of(&sim, &self.ports);
                self.sim = sim;
            }
            Err(e) => {
                self.running = false;
                self.note(e);
            }
        }
        self.project = project;
    }

    fn editable(&self, block: &str, port: &str) -> bool {
        self.sim.computed(block) == Some(Computed::Manual)
            || self.sim.block_var(block).is_some()
            || self.sim.bench_input(block, port).is_some()
            || self.sim.stored_target(block, port)
    }

    /// How the output is set by hand; `None` — the schema computes it.
    fn edit_of(&self, block: &str, port: &str) -> Option<Edit> {
        let plain = |edit, int| Edit {
            edit,
            hint: None,
            min: None,
            max: None,
            int,
        };
        match self.sim.bench_input(block, port) {
            Some(BenchInput::Digital { pin }) => Some(Edit {
                hint: Some(format!("Пин {pin}")),
                ..plain("bool", false)
            }),
            Some(BenchInput::Analog { pin }) => Some(Edit {
                hint: Some(format!("Пин {pin}: отсчёты АЦП")),
                min: Some(0.0),
                max: Some(4095.0),
                ..plain("number", true)
            }),
            Some(BenchInput::Rate { pin }) => Some(Edit {
                hint: Some(format!("Пин {pin}: частота, Гц")),
                ..plain("number", false)
            }),
            // Sensors in time, Modbus, UART and the network get their menus in the second pass.
            Some(_) => None,
            None if !self.editable(block, port) => None,
            None => Some(match self.sim.output_type(block, port)? {
                SignalType::Bool => plain("bool", false),
                SignalType::Int => plain("number", true),
                SignalType::String => plain("text", false),
                _ => plain("number", false),
            }),
        }
    }

    /// Only computed numeric / Bool outputs not already editable by bench or variable controls.
    fn force_edit(&self, block: &str, port: &str) -> Option<Edit> {
        if !matches!(
            self.sim.computed(block),
            Some(Computed::Builtin | Computed::Module)
        ) || self.editable(block, port)
            || self.sim.bench_input(block, port).is_some()
        {
            return None;
        }
        let (edit, int) = match self.sim.output_type(block, port)? {
            SignalType::Bool => ("bool", false),
            SignalType::Int => ("number", true),
            SignalType::Float => ("number", false),
            _ => return None,
        };
        Some(Edit {
            edit,
            hint: Some(
                if self.sim.output_forced(block, port) {
                    "Форсировано · правый щелчок — снять"
                } else {
                    "Щелчок — форсировать в симуляции"
                }
                .to_owned(),
            ),
            min: None,
            max: None,
            int,
        })
    }

    fn value_of(&self, block: &str, port: &str) -> Option<Value> {
        let ty = self.sim.output_type(block, port)?;
        if ty == SignalType::String {
            return self
                .sim
                .output_text(block, port)
                .map(|t| Value::from(t.to_owned()));
        }
        let v = self.sim.output(block, port)?;
        Some(match ty {
            SignalType::Bool => Value::Bool(v != 0.0),
            SignalType::Int => Value::from(v.round() as i64),
            // f32 is what the board keeps, so the window shows the same digits.
            _ => {
                serde_json::Number::from_f64(f64::from(v as f32)).map_or(Value::Null, Value::Number)
            }
        })
    }

    fn frame(&self) -> SimFrame {
        let time = self.sim.time_ms();
        let window = self.flip_window_ms();
        let ports = self
            .ports
            .iter()
            .zip(&self.flips)
            .filter_map(|((block, port), flips)| {
                let value = self.value_of(block, port)?;
                let edit = self
                    .edit_of(block, port)
                    .or_else(|| self.force_edit(block, port));
                let forced = self.sim.output_forced(block, port);
                let hz = if forced {
                    None
                } else {
                    flips.as_ref().and_then(|f| f.hz(time, window))
                };
                Some((
                    format!("{block}.{port}"),
                    SimPort {
                        value,
                        edit,
                        hz,
                        forced,
                    },
                ))
            })
            .collect();
        SimFrame {
            running: self.running,
            time_ms: time,
            speed: self.speed,
            notes: self.notes.clone(),
            ports,
        }
    }

    /// Sets a hand-driven output, by the same rules as the egui editor.
    fn set(&mut self, key: &str, value: &Value) -> Result<(), String> {
        let (block, port) = key
            .split_once('.')
            .ok_or_else(|| format!("«{key}»: нужен «блок.порт»"))?;
        let number = match value {
            Value::Bool(on) => Some(f64::from(u8::from(*on))),
            Value::Number(n) => n.as_f64(),
            _ => None,
        };
        if self.edit_of(block, port).is_none() {
            if self.force_edit(block, port).is_none() {
                return Err(format!("выход «{key}» недоступен для ввода"));
            }
            let force = match (value, self.sim.output_type(block, port)) {
                (Value::Null, _) => None,
                (Value::Bool(_), Some(SignalType::Bool)) => number,
                (Value::Number(_), Some(SignalType::Int | SignalType::Float)) => number,
                _ => return Err(format!("«{key}»: неверный тип значения")),
            };
            if !self.sim.force_output(block, port, force) {
                return Err(format!("не удалось форсировать «{key}»"));
            }
            return Ok(());
        }
        match self.sim.bench_input(block, port) {
            Some(BenchInput::Digital { pin }) => {
                let on = number.ok_or_else(|| format!("«{key}»: нужно 0/1"))? != 0.0;
                // A digital input with its own `inverted` reads the opposite of the pin level.
                let inverted = self
                    .project
                    .logic
                    .block(block)
                    .is_some_and(|b| b.params.get("inverted") == Some(&ParamValue::Bool(true)));
                self.sim
                    .set_pin_level(pin, f64::from(u8::from(on != inverted)));
                return Ok(());
            }
            Some(BenchInput::Analog { pin }) => {
                let v = number.ok_or_else(|| format!("«{key}»: нужно число"))?;
                self.sim.set_pin_level(pin, v.round().clamp(0.0, 4095.0));
                return Ok(());
            }
            Some(BenchInput::Rate { pin }) => {
                let v = number.ok_or_else(|| format!("«{key}»: нужно число"))?;
                self.sim.set_pin_level(pin, v);
                return Ok(());
            }
            _ => {}
        }
        let var = self.sim.block_var(block).map(str::to_owned);
        if let Value::String(text) = value {
            match var {
                Some(var) => self.sim.set_var_text(&var, text),
                None => self.sim.set_output_text(block, port, text),
            };
            return Ok(());
        }
        let mut v = number.ok_or_else(|| format!("«{key}»: нужно значение"))?;
        if !v.is_finite() {
            return Err(format!("«{key}»: число вне диапазона"));
        }
        if self.sim.output_type(block, port) == Some(SignalType::Int) {
            v = v.round();
        }
        match var {
            Some(var) => self.sim.set_var(&var, v),
            None if self.sim.stored_target(block, port) => self.sim.set_stored(block, port, v),
            None => self.sim.set_output(block, port, v),
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump() -> (Project, Library) {
        let mut state = crate::state::AppState::new();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump");
        state.open(&path).expect("examples/pump opens");
        (
            state.project_copy().expect("open project"),
            state.library_data().clone(),
        )
    }

    #[test]
    fn frame_lists_outputs_and_hand_inputs() {
        let (project, lib) = pump();
        let runner = Runner::new(project, lib).expect("simulation of pump");
        let frame = runner.frame();
        assert!(frame.running);
        let delay = frame
            .ports
            .get("delay.out")
            .expect("timer output in the frame");
        assert_eq!(delay.value, Value::Bool(false));
        assert_eq!(delay.edit.as_ref().map(|e| e.edit), Some("bool"));
        assert!(!delay.forced);
        // The analog input reads the bench pin: a number the user sets.
        let sensor = frame.ports.get("sensor.out").expect("sensor output");
        assert_eq!(sensor.edit.as_ref().map(|e| e.edit), Some("number"));
    }

    #[test]
    fn computed_output_can_be_forced_and_released() {
        let (project, lib) = pump();
        let mut runner = Runner::new(project, lib).expect("simulation of pump");
        runner.set("delay.out", &Value::Bool(true)).unwrap();
        runner.sim.step(SCAN_MS).unwrap();
        let frame = runner.frame();
        assert_eq!(frame.ports["delay.out"].value, Value::Bool(true));
        assert!(frame.ports["delay.out"].forced);
        runner.set("delay.out", &Value::Null).unwrap();
        assert_eq!(runner.frame().ports["delay.out"].value, Value::Bool(false));
        assert!(!runner.frame().ports["delay.out"].forced);
        assert!(runner.set("delay.out", &Value::from(3)).is_err());
        assert!(runner.set("nonsense", &Value::Bool(true)).is_err());
    }

    #[test]
    fn analog_pin_drives_the_schema() {
        let (project, lib) = pump();
        let mut runner = Runner::new(project, lib).expect("simulation of pump");
        runner
            .set("sensor.out", &Value::from(4095))
            .expect("set the pin");
        runner.sim.step(SCAN_MS).expect("step");
        let frame = runner.frame();
        assert_eq!(frame.ports["sensor.out"].value, Value::from(4095));
    }

    fn flipping(count: u64, gap_ms: u64) -> Flips {
        let mut flips = Flips::default();
        for i in 0..=count {
            flips.observe(i % 2 == 1, i * gap_ms);
        }
        flips
    }

    #[test]
    fn fast_flips_give_the_rate() {
        // 10 flips 20 ms apart: a period of 40 ms.
        assert_eq!(flipping(10, 20).hz(200, 264), Some(25));
        // The ring keeps the last 16 of 40 flips 10 ms apart: one flip a scan.
        assert_eq!(flipping(40, 10).hz(400, 264), Some(50));
    }

    #[test]
    fn slow_or_old_flips_give_no_rate() {
        assert_eq!(flipping(3, 20).hz(60, 264), None);
        assert_eq!(flipping(10, 20).hz(10_000, 264), None);
    }

    #[test]
    fn first_value_is_not_a_flip() {
        let mut flips = Flips::default();
        flips.observe(true, 0);
        flips.observe(true, 10);
        assert_eq!(flips.len, 0);
        flips.observe(false, 20);
        assert_eq!(flips.len, 1);
    }

    #[test]
    fn new_simulation_has_no_fast_signals() {
        let (project, lib) = pump();
        let runner = Runner::new(project, lib).expect("simulation of pump");
        assert!(runner.frame().ports.values().all(|p| p.hz.is_none()));
        assert!(
            runner.flips.iter().any(Option::is_some),
            "pump has bool outputs"
        );
    }

    #[test]
    fn same_project_keeps_the_simulation() {
        let (project, lib) = pump();
        let mut runner = Runner::new(project.clone(), lib).expect("simulation of pump");
        runner.sim.step(SCAN_MS * 10).expect("step");
        let time = runner.sim.time_ms();
        runner.follow(project);
        assert_eq!(runner.sim.time_ms(), time);
    }
}
