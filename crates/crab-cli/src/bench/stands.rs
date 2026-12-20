//! Test stands of `crablogic bench`: projects built in memory from templates, so the size is a
//! number. Every block of a chain feeds the next one, so none is optimised away and every block
//! runs on every step.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crab_core::{
    Block, BlockPos, BoardConfig, Layout, Link, Logic, ParamValue, PortRef, Project, ProjectConfig,
    ProjectInfo, UartConfig,
};

use super::secrets::{Net, Secrets, WifiSettings};

/// Chips the Rust master exists for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    Esp32,
    Esp32c3,
    Esp32s3,
}

/// Pins a stand may use on a chip: ones that are free on a bare dev board.
pub struct Pins {
    /// Output pin the chains end on (not an ADC or a call-stand pin).
    pub out: i64,
    pub gpio: &'static [i64],
    pub adc: &'static [i64],
    pub i2c: (i64, i64),
    /// UART number, RX, TX.
    pub uart: (u8, i64, i64),
}

impl Chip {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "esp32" => Some(Self::Esp32),
            "esp32c3" => Some(Self::Esp32c3),
            "esp32s3" => Some(Self::Esp32s3),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Esp32 => "esp32",
            Self::Esp32c3 => "esp32c3",
            Self::Esp32s3 => "esp32s3",
        }
    }

    pub fn fqbn(self) -> String {
        format!("esp32:esp32:{}", self.name())
    }

    /// Work blocks of the whole-project stand (`specs/module-ram`): what the board must take.
    pub fn project_blocks(self) -> usize {
        match self {
            Self::Esp32 | Self::Esp32s3 => 200,
            Self::Esp32c3 => 150,
        }
    }

    pub fn pins(self) -> Pins {
        match self {
            Self::Esp32 => Pins {
                out: 4,
                gpio: &[4, 5, 13, 14, 18, 19, 23, 25, 26, 27],
                adc: &[32, 33, 34, 35, 36, 39],
                i2c: (21, 22),
                uart: (1, 32, 33),
            },
            Self::Esp32c3 => Pins {
                out: 5,
                gpio: &[0, 1, 2, 3, 4, 5, 6, 7],
                adc: &[0, 1, 2, 3, 4],
                i2c: (8, 9),
                uart: (1, 6, 7),
            },
            Self::Esp32s3 => Pins {
                out: 4,
                gpio: &[4, 5, 6, 7, 15, 16, 17, 18, 21, 38],
                adc: &[1, 2, 3, 4, 5, 6],
                i2c: (8, 9),
                uart: (1, 17, 18),
            },
        }
    }
}

/// Interpreter or AOT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Interp,
    Aot,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Interp => "interp",
            Self::Aot => "aot",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// A generator and an output only: the baseline of the call costs.
    Empty,
    Logic,
    Float,
    Timers,
    Text,
    GpioIn,
    GpioOut,
    Adc,
    I2c,
    Retain,
    Uart,
    /// The float sheet of 100 blocks with Wi-Fi and MQTT publishing every 100 ms.
    Net,
    /// The board is a Modbus TCP slave over Wi-Fi (20 registers fed by a float chain); the PC polls it.
    ModbusTcp,
    /// The logic sheet of 100 blocks at a 1 ms period with Wi-Fi, MQTT and a Modbus TCP slave.
    Cycle,
    /// Copies of a small sheet until the board takes no more.
    Sheets,
    /// A whole project of the 50/30/20 mix ([`Chip::project_blocks`] work blocks) in sheets of the
    /// size `n`: does it fit and run.
    Project,
    /// The same with Wi-Fi and MQTT on sheet 1.
    ProjectNet,
    /// Module restart and board reset timing (the logic sheet of 100 blocks).
    Restart,
}

impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Logic => "logic",
            Self::Float => "float",
            Self::Timers => "timers",
            Self::Text => "text",
            Self::GpioIn => "gpio_in",
            Self::GpioOut => "gpio_out",
            Self::Adc => "adc",
            Self::I2c => "i2c",
            Self::Retain => "retain",
            Self::Uart => "uart",
            Self::Net => "net",
            Self::ModbusTcp => "modbus_tcp",
            Self::Cycle => "cycle",
            Self::Sheets => "sheets",
            Self::Project => "project",
            Self::ProjectNet => "project_net",
            Self::Restart => "restart",
        }
    }

    /// A stand of the call-cost table: `N` identical calls of the master.
    pub fn is_call(self) -> bool {
        matches!(
            self,
            Self::GpioIn | Self::GpioOut | Self::Adc | Self::I2c | Self::Retain | Self::Uart
        )
    }

    /// Stands of this family come in several sizes.
    fn has_size(self) -> bool {
        matches!(
            self,
            Self::Logic
                | Self::Float
                | Self::Timers
                | Self::Text
                | Self::Net
                | Self::ModbusTcp
                | Self::Project
                | Self::ProjectNet
                | Self::Restart
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stand {
    /// `logic_100_aot`, `gpio_in_aot`: family, size (when it has one), mode.
    pub id: String,
    pub family: Family,
    /// Blocks asked for (a call stand: the number of calls; the real count is in [`Built`]).
    pub n: usize,
    pub mode: Mode,
}

impl Stand {
    fn new(family: Family, n: usize, mode: Mode) -> Self {
        let id = if family == Family::Cycle {
            format!("cycle_1ms_{}", mode.name())
        } else if family.has_size() {
            format!("{}_{n}_{}", family.name(), mode.name())
        } else {
            format!("{}_{}", family.name(), mode.name())
        };
        Self {
            id,
            family,
            n,
            mode,
        }
    }
}

/// Sizes of the sheet stands.
pub const SIZES: [usize; 3] = [10, 100, 500];
/// Calls in one call stand (fewer if the chip has fewer pins for it).
pub const CALLS: usize = 8;
/// Holding registers of the Modbus stand.
pub const MODBUS_REGISTERS: usize = 20;
/// Logic blocks of the `cycle_1ms` stand.
pub const CYCLE_BLOCKS: usize = 100;
/// Cycle period of the `cycle_1ms` stand, ms.
pub const CYCLE_PERIOD_MS: u32 = 1;
/// Most sheets the memory stand tries.
pub const MAX_SHEETS: usize = 20;
/// Work blocks per sheet of the whole-project stands: many small sheets and a few big ones.
pub const PROJECT_LAYOUTS: [usize; 2] = [10, 20];

/// Sheets and work blocks per sheet of a project stand with `n` asked per sheet. The C3 takes
/// 150 blocks, which 20 per sheet does not divide: its big layout is 15 per sheet.
pub fn project_layout(chip: Chip, n: usize) -> (usize, usize) {
    let per_sheet = if chip == Chip::Esp32c3 && n == 20 {
        15
    } else {
        n
    };
    (chip.project_blocks() / per_sheet, per_sheet)
}

/// Gates, float operations and other blocks (timers) of a sheet of `n` work blocks:
/// 50% / 30% / 20% (10 → 5, 3, 2).
pub fn mix_counts(n: usize) -> (usize, usize, usize) {
    let logic = n / 2;
    let math = n * 3 / 10;
    (logic, math, n - logic - math)
}

/// All stands in the order they run.
pub fn standard_stands() -> Vec<Stand> {
    let mut stands = Vec::new();
    for family in [Family::Logic, Family::Float, Family::Timers, Family::Text] {
        for n in SIZES {
            for mode in [Mode::Aot, Mode::Interp] {
                stands.push(Stand::new(family, n, mode));
            }
        }
    }
    stands.push(Stand::new(Family::Empty, 0, Mode::Aot));
    for family in [
        Family::GpioIn,
        Family::GpioOut,
        Family::Adc,
        Family::I2c,
        Family::Retain,
        Family::Uart,
    ] {
        stands.push(Stand::new(family, CALLS, Mode::Aot));
    }
    stands.push(Stand::new(Family::Net, 100, Mode::Aot));
    stands.push(Stand::new(Family::ModbusTcp, 100, Mode::Aot));
    stands.push(Stand::new(Family::Cycle, CYCLE_BLOCKS, Mode::Aot));
    stands.push(Stand::new(Family::Sheets, 0, Mode::Aot));
    for family in [Family::Project, Family::ProjectNet] {
        for per_sheet in PROJECT_LAYOUTS {
            stands.push(Stand::new(family, per_sheet, Mode::Aot));
        }
    }
    stands.push(Stand::new(Family::Restart, 100, Mode::Aot));
    stands
}

/// A stand turned into a project.
pub struct Built {
    pub project: Project,
    /// Blocks of the project.
    pub blocks: usize,
    /// Calls per step for a call stand, 0 otherwise.
    pub calls: usize,
}

pub fn build_project(
    stand: &Stand,
    chip: Chip,
    secrets: Option<&Secrets>,
) -> Result<Built, String> {
    let mut b = Builder::new(stand.id.as_str(), chip);
    let pins = chip.pins();
    let mut calls = 0;
    match stand.family {
        Family::Empty => b.logic_sheet(1, 0, true),
        Family::Logic | Family::Restart => b.logic_sheet(1, stand.n, true),
        Family::Float => {
            b.float_sheet(stand.n);
        }
        Family::Timers => b.timers_sheet(stand.n),
        Family::Text => b.text_sheet(stand.n),
        Family::Net => {
            let net = secrets
                .and_then(Secrets::net)
                .ok_or("нет настроек Wi-Fi и MQTT в bench/secrets.toml")?;
            let last = b.float_sheet(stand.n);
            b.net(&net, &last);
        }
        Family::ModbusTcp => {
            let wifi = secrets
                .and_then(Secrets::wifi)
                .ok_or("нет настроек Wi-Fi в bench/secrets.toml")?;
            b.modbus_tcp(&wifi, stand.n);
        }
        Family::Cycle => {
            let net = secrets
                .and_then(Secrets::net)
                .ok_or("нет настроек Wi-Fi и MQTT в bench/secrets.toml")?;
            b.project.config.run.period_ms = CYCLE_PERIOD_MS;
            b.logic_sheet(1, stand.n, true);
            let source = b.adc_float();
            b.net(&net, &source);
            b.modbus_slave(&source);
        }
        Family::Sheets => b.logic_sheet(1, 10, false),
        Family::Project | Family::ProjectNet => {
            let (sheets, per_sheet) = project_layout(chip, stand.n);
            let mut first_float = String::new();
            for sheet in 1..=sheets {
                let float_out = b.mixed_sheet(sheet as u32, per_sheet);
                if sheet == 1 {
                    first_float = float_out;
                }
            }
            if stand.family == Family::ProjectNet {
                let net = secrets
                    .and_then(Secrets::net)
                    .ok_or("нет настроек Wi-Fi и MQTT в bench/secrets.toml")?;
                // Wi-Fi and MQTT blocks sit on sheet 1, like the real project would have them.
                b.sheet = 1;
                b.net(&net, &first_float);
            }
        }
        family => calls = b.calls(family, stand.n.min(pins.gpio.len()), &pins),
    }
    Ok(Built {
        blocks: b.project.logic.blocks.len(),
        calls,
        project: b.project,
    })
}

/// The project of the memory stand with `k` sheets of 10 work blocks of the 50/30/20 mix (as the
/// user chose on 15.11.2026: half logic, 30% math, the rest timers). Helpers (the generator and
/// the constant) come on top.
pub fn sheets_project(chip: Chip, k: usize) -> Project {
    let mut b = Builder::new("bench_sheets", chip);
    for sheet in 1..=k {
        b.mixed_sheet(sheet as u32, 10);
    }
    b.project
}

/// The old memory stand: `k` sheets of 10 logic blocks (kept to compare with `history.md`).
pub fn sheets_project_logic(chip: Chip, k: usize) -> Project {
    let mut b = Builder::new("bench_sheets", chip);
    for sheet in 1..=k {
        b.logic_sheet(sheet as u32, 10, false);
    }
    b.project
}

struct Builder {
    project: Project,
    sheet: u32,
}

impl Builder {
    fn new(name: &str, chip: Chip) -> Self {
        let project = Project {
            panel: Default::default(),
            panel_layout: Default::default(),
            dashboard: None,
            path: PathBuf::from("bench").join(format!("{name}.crab")),
            config: ProjectConfig {
                zigbee_device: Vec::new(),
                project: ProjectInfo {
                    name: name.to_owned(),
                    description: String::new(),
                    id: String::new(),
                    password: String::new(),
                    open_network: false,
                    embed: false,
                },
                board: BoardConfig {
                    fqbn: chip.fqbn(),
                    model: None,
                    port: None,
                    host: None,
                    options: BTreeMap::new(),
                },
                uart: Vec::new(),
                retain: Default::default(),
                run: Default::default(),
                i2c: Default::default(),
            },
            logic: Logic::default(),
            layout: Layout::default(),
        };
        Self { project, sheet: 1 }
    }

    fn add(&mut self, id: &str, kind: &str, params: &[(&str, ParamValue)]) {
        let block = Block {
            id: id.to_owned(),
            kind: kind.to_owned(),
            params: params
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            ..Default::default()
        };
        self.project.logic.blocks.push(block);
        let at = self.project.layout.blocks.len() as i32 * 10;
        self.project.layout.blocks.insert(
            id.to_owned(),
            BlockPos {
                sheet: self.sheet,
                x: at,
                y: 0,
            },
        );
    }

    fn constant(&mut self, id: &str, port: &str, value: ParamValue) {
        let block = self
            .project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == id)
            .expect("block added before");
        block.consts.insert(port.to_owned(), value);
    }

    fn link(&mut self, from: &str, to: &str) {
        self.project.logic.links.push(Link {
            from: from.parse::<PortRef>().expect("valid reference"),
            to: to.parse::<PortRef>().expect("valid reference"),
        });
    }

    fn chip(&self) -> Chip {
        if self.project.config.board.fqbn.ends_with("c3") {
            Chip::Esp32c3
        } else if self.project.config.board.fqbn.ends_with("s3") {
            Chip::Esp32s3
        } else {
            Chip::Esp32
        }
    }

    /// A generator, `n` gates in a chain and (with `sink`) an output pin.
    fn logic_sheet(&mut self, sheet: u32, n: usize, sink: bool) {
        self.sheet = sheet;
        let p = format!("s{sheet}_");
        let src = format!("{p}gen");
        self.generator(&src);
        let mut prev = format!("{src}.out");
        for i in 0..n {
            let id = format!("{p}g{i}");
            let kind = ["and", "or", "xor", "not"][i % 4];
            self.add(&id, kind, &[]);
            if kind == "not" {
                self.link(&prev, &format!("{id}.in"));
            } else {
                self.link(&prev, &format!("{id}.a"));
                self.link(&format!("{src}.out"), &format!("{id}.b"));
            }
            prev = format!("{id}.out");
        }
        if sink {
            self.sink_bool(&prev);
        }
    }

    /// A sheet of `n` work blocks in the 50/30/20 mix ([`mix_counts`]): gates after a generator,
    /// float operations after a constant, timers fed by the generator. Ids carry the sheet number,
    /// so many sheets live in one project. Returns the last float output.
    fn mixed_sheet(&mut self, sheet: u32, n: usize) -> String {
        let (gates, ops, timers) = mix_counts(n);
        self.logic_sheet(sheet, gates, false);
        let p = format!("s{sheet}_");
        let source = format!("{p}c");
        self.add(&source, "constant", &[("value", ParamValue::Float(1.5))]);
        let mut prev = format!("{source}.out");
        for i in 0..ops {
            let id = format!("{p}m{i}");
            self.add(&id, ["add", "mul", "sub"][i % 3], &[]);
            self.constant(&id, "b", ParamValue::Float(1.0));
            self.link(&prev, &format!("{id}.a"));
            prev = format!("{id}.out");
        }
        let float_out = prev;
        let mut prev = format!("{p}gen.out");
        for i in 0..timers {
            let id = format!("{p}t{i}");
            let kind = if i % 2 == 0 { "timer_on" } else { "timer_off" };
            self.add(&id, kind, &[("time", ParamValue::Text("1ms".into()))]);
            self.link(&prev, &format!("{id}.in"));
            prev = format!("{id}.out");
        }
        float_out
    }

    fn generator(&mut self, id: &str) {
        self.add(
            id,
            "generator",
            &[
                ("time_on", ParamValue::Text("100ms".into())),
                ("time_off", ParamValue::Text("100ms".into())),
            ],
        );
    }

    /// The chain's last bool output goes to a pin.
    fn sink_bool(&mut self, from: &str) {
        let pin = self.chip().pins().out;
        let id = format!("s{}_out", self.sheet);
        self.add(&id, "digital_out", &[("pin", ParamValue::Int(pin))]);
        self.link(from, &format!("{id}.in"));
    }

    /// An ADC reading as a float: the source of the float and text chains.
    fn adc_float(&mut self) -> String {
        let pin = self.chip().pins().adc[0];
        self.add("adc", "analog_in", &[("pin", ParamValue::Int(pin))]);
        self.add("adc_f", "int_to_float", &[]);
        self.link("adc.out", "adc_f.in");
        "adc_f.out".into()
    }

    /// Ends a float chain: compares with a limit and drives the output pin.
    fn sink_float(&mut self, from: &str) {
        self.add("limit", "compare", &[("op", ParamValue::Int(4))]);
        self.constant("limit", "b", ParamValue::Float(0.5));
        self.link(from, "limit.a");
        self.sink_bool("limit.out");
    }

    /// Returns the output of the last chain block (`block.out`).
    fn float_sheet(&mut self, n: usize) -> String {
        let mut prev = self.adc_float();
        for i in 0..n {
            let id = format!("f{i}");
            let kind = ["add", "mul", "sub", "div"][i % 4];
            self.add(&id, kind, &[]);
            self.constant(&id, "b", ParamValue::Float(1.0));
            self.link(&prev, &format!("{id}.a"));
            prev = format!("{id}.out");
        }
        self.sink_float(&prev);
        prev
    }

    fn timers_sheet(&mut self, n: usize) {
        self.generator("gen");
        let mut prev = "gen.out".to_owned();
        for i in 0..n {
            let id = format!("t{i}");
            let kind = if i % 2 == 0 { "timer_on" } else { "timer_off" };
            self.add(&id, kind, &[("time", ParamValue::Text("1ms".into()))]);
            self.link(&prev, &format!("{id}.in"));
            prev = format!("{id}.out");
        }
        self.sink_bool(&prev);
    }

    /// float -> text -> length -> float, round and round.
    fn text_sheet(&mut self, n: usize) {
        let mut prev = self.adc_float();
        let mut last_is_text = false;
        for i in 0..n {
            let id = format!("x{i}");
            match i % 3 {
                0 => {
                    self.add(&id, "num_to_text", &[("decimals", ParamValue::Int(1))]);
                    last_is_text = true;
                }
                1 => {
                    self.add(&id, "text_length", &[]);
                    last_is_text = false;
                }
                _ => {
                    self.add(&id, "int_to_float", &[]);
                    last_is_text = false;
                }
            }
            self.link(&prev, &format!("{id}.in"));
            prev = format!("{id}.out");
        }
        if last_is_text {
            self.add("x_end", "text_length", &[]);
            self.link(&prev, "x_end.in");
            prev = "x_end.out".into();
        }
        self.sink_float(&prev);
    }

    /// `n` blocks of one kind, each on its own pin or address. Returns how many were added.
    fn calls(&mut self, family: Family, n: usize, pins: &Pins) -> usize {
        self.generator("gen");
        let mut count = 0;
        for i in 0..n {
            let id = format!("c{i}");
            match family {
                Family::GpioIn => {
                    self.add(&id, "digital_in", &[("pin", ParamValue::Int(pins.gpio[i]))]);
                }
                Family::GpioOut => {
                    self.add(
                        &id,
                        "digital_out",
                        &[("pin", ParamValue::Int(pins.gpio[i]))],
                    );
                    self.link("gen.out", &format!("{id}.in"));
                }
                Family::Adc => {
                    let Some(&pin) = pins.adc.get(i) else { break };
                    self.add(&id, "analog_in", &[("pin", ParamValue::Int(pin))]);
                }
                Family::I2c => self.add(
                    &id,
                    "pcf8574_in",
                    &[
                        ("address", ParamValue::Int(32 + i as i64)),
                        ("sda", ParamValue::Int(pins.i2c.0)),
                        ("scl", ParamValue::Int(pins.i2c.1)),
                        ("count", ParamValue::Int(1)),
                        ("period", ParamValue::Text("1ms".into())),
                    ],
                ),
                Family::Retain => {
                    self.add(&id, "flash_store", &[]);
                    self.constant(&id, "in", ParamValue::Float(1.0));
                    self.constant(&id, "save", ParamValue::Bool(false));
                }
                Family::Uart => {
                    if i == 0 {
                        let (number, rx, tx) = pins.uart;
                        self.project.config.uart = vec![UartConfig {
                            number,
                            speed: 115_200,
                            rx,
                            tx,
                            ..UartConfig::default()
                        }];
                    }
                    self.add(
                        &id,
                        "uart_send",
                        &[
                            ("port", ParamValue::Int(i64::from(pins.uart.0))),
                            ("trigger", ParamValue::Int(1)),
                        ],
                    );
                    self.link("gen.out", &format!("{id}.en"));
                    self.constant(&id, "value", ParamValue::Int(7));
                }
                _ => unreachable!("not a call stand"),
            }
            count += 1;
        }
        count
    }

    /// Wi-Fi, a Modbus TCP slave with [`MODBUS_REGISTERS`] holding registers, and a float chain of
    /// `n` blocks whose evenly spaced outputs are written to the registers (two per float).
    fn modbus_tcp(&mut self, wifi: &WifiSettings, n: usize) {
        let _ = self.float_sheet(n);
        self.add(
            "wifi",
            "wifi",
            &[
                ("ssid", ParamValue::Text(wifi.ssid.clone())),
                ("password", ParamValue::Text(wifi.password.clone())),
            ],
        );
        let floats = MODBUS_REGISTERS / 2;
        self.modbus_slave_with(|k| format!("f{}.out", ((k + 1) * n / floats).saturating_sub(1)));
    }

    /// The slave with every register pair fed from one float output (Wi-Fi is added elsewhere).
    fn modbus_slave(&mut self, source: &str) {
        self.modbus_slave_with(|_| source.to_owned());
    }

    /// The slave block and one `modbus_tag` per register pair, fed from `tap(k)`.
    fn modbus_slave_with(&mut self, tap: impl Fn(usize) -> String) {
        // The table size comes from the float tags below, not from a parameter of the slave.
        self.add("slave", "modbus_tcp_slave", &[]);
        for k in 0..MODBUS_REGISTERS / 2 {
            let id = format!("reg{k}");
            self.add(
                &id,
                "modbus_tag",
                &[
                    ("device", ParamValue::Text("slave".into())),
                    ("table", ParamValue::Text("holding".into())),
                    ("kind", ParamValue::Text("float".into())),
                    ("reg", ParamValue::Int(2 * k as i64)),
                ],
            );
            self.link(&tap(k), &format!("{id}.in_f"));
        }
    }

    fn net(&mut self, net: &Net, last: &str) {
        self.add(
            "wifi",
            "wifi",
            &[
                ("ssid", ParamValue::Text(net.ssid.clone())),
                ("password", ParamValue::Text(net.wifi_password.clone())),
            ],
        );
        self.add(
            "broker",
            "mqtt",
            &[
                ("broker", ParamValue::Text(net.host.clone())),
                ("port", ParamValue::Int(i64::from(net.port))),
                ("user", ParamValue::Text(net.user.clone())),
                ("password", ParamValue::Text(net.mqtt_password.clone())),
                ("client_id", ParamValue::Text("crabbench".into())),
            ],
        );
        self.add(
            "pub",
            "mqtt_publish",
            &[
                ("topic", ParamValue::Text("crab/bench".into())),
                ("trigger", ParamValue::Int(2)),
                ("period", ParamValue::Int(100)),
            ],
        );
        self.link(last, "pub.value");
    }
}
