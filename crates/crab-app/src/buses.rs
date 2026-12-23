//! The «UART», «Modbus», «Радио» and «Дисплеи» folders of the left panel
//! (specs/tauri-ui/left-panel.md, stages 4 and 5), as in the egui editor (`uartpanel.rs`,
//! `modbuspanel.rs`, `radiopanel.rs`, `displaypanel.rs`).
//! UARTs are `[[uart]]` entries of `project.toml`; the blocks of exchange, Modbus roles, slave
//! devices, tags and radio blocks wait in the tree until they are dragged onto a sheet.
//!
//! The Modbus helpers (`next_unit`, `free_tag_id`, `cascade_ids`, …) mirror `modbuspanel.rs` of
//! the egui editor; keep the two in step until they move into `crab-core`.

use std::collections::HashSet;

use crab_core::modbus_map::{slot_size, ModbusConflict, TagDirection};
use crab_core::pins::{pin_uses, BoardLayout};
use crab_core::uart::{block_configs, block_uarts, chip_uarts, UartConfig};
use crab_core::{Block, BlockPos, Library, Logic, ParamValue, PinMode, Project, UartAccess};
use serde::{Deserialize, Serialize};

pub(crate) fn sensor_profile_slot(block: &Block) -> (i64, i64) {
    let param = |key, default| match block.params.get(key) {
        Some(ParamValue::Int(value)) => *value,
        _ => default,
    };
    (param("profile", 0), param("slot", 1))
}

/// A block row of these folders: dragged onto a sheet whole, found, opened, deleted.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockRow {
    pub id: String,
    /// The caption of the row (the id, or the id with details).
    pub caption: String,
    /// Signal type for the colour of a Modbus tag (`bool`, `int`, `float`); empty — the text colour.
    pub ty: String,
    pub placed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UartTree {
    pub ports: Vec<UartItem>,
    /// Blocks of exchange: one reader per port, and any number of senders.
    pub reads: Vec<BlockRow>,
    pub sends: Vec<BlockRow>,
    pub can_add_read: bool,
    /// Available ports as block parameters, with USB represented by -1.
    pub read_ports: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UartItem {
    pub number: u8,
    /// The settings when the UART is switched on in the project.
    pub config: Option<UartConfig>,
    /// A settings block on a sheet that sets the UART up (then it has no switch).
    pub block: Option<String>,
    /// This port can be dragged from the tree to create or move its control block.
    pub pullable: bool,
    pub control: Option<String>,
    /// Other blocks that use the UART.
    pub users: Vec<String>,
    /// The chip of the board has no such UART.
    pub missing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoleGroup {
    pub kind: String,
    /// «+ RTU Master», …
    pub caption: String,
    pub hint: String,
    pub can_add: bool,
    pub blocks: Vec<RoleBlock>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoleBlock {
    pub row: BlockRow,
    /// A master: its slave devices (`None` for a slave role, which holds tags directly).
    pub devices: Option<Vec<DeviceItem>>,
    /// The master takes no more slaves («Макс. slave»).
    pub full: bool,
    /// Tags of a slave role.
    pub tags: Vec<TagItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceItem {
    pub id: String,
    /// «dev1 · Unit 3 · 192.168.1.5:502».
    pub caption: String,
    pub tags: Vec<TagItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TagItem {
    #[serde(flatten)]
    pub row: BlockRow,
    /// Conflicts of the tag, in the words of the check.
    pub conflicts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DisplayGroup {
    /// `oled` or `lcd`.
    pub kind: String,
    /// «+ OLED», «+ LCD».
    pub caption: String,
    pub displays: Vec<DisplayItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DisplayItem {
    /// Caption «id (model)».
    pub row: BlockRow,
    /// The display has a menu block.
    pub menu: bool,
}

/// A change of these folders (`bus_edit`); every change is one undo step.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BusEdit {
    /// Switches a UART on (default settings) or off.
    UartToggle {
        number: u8,
        on: bool,
    },
    UartReadAdd {
        port: i64,
    },
    /// Places the control block for an enabled UART; a repeated drag moves it.
    UartPlace {
        number: u8,
        sheet: u32,
        x: i32,
        y: i32,
    },
    /// Stores the settings of a switched-on UART.
    UartSet {
        config: UartConfig,
    },
    /// Transfers a legacy settings block to the port and removes the block in one edit.
    UartMigrate {
        config: UartConfig,
    },
    /// Adds a block that waits in the tree: a UART, Modbus or radio kind.
    Add {
        kind: String,
    },
    /// Adds a slave device under a master, with the next free Unit ID.
    AddDevice {
        master: String,
    },
    /// Adds a tag to a device or a slave role, at the next free Holding address.
    AddTag {
        owner: String,
    },
    /// Removes a block with what hangs on it (devices and tags of a master, menus of a display, …).
    Remove {
        id: String,
    },
    /// Adds a menu block to a display (on the display's sheet) or removes its menus.
    DisplayMenu {
        display: String,
        on: bool,
    },
    /// Sets the shared I2C bus of the project (`[i2c]`).
    I2cSet {
        sda: i64,
        scl: i64,
    },
    /// Clears the shared I2C bus: the board's default bus applies again.
    I2cClear,
    /// Creates an independent virtual Zigbee device (`[[zigbee_device]]`) on a free slot (0..=3).
    ZigbeeDeviceAdd {
        kind: String,
        name: String,
    },
    /// Deletes a virtual Zigbee device and all endpoint blocks attached to it.
    ZigbeeDeviceRemove {
        id: String,
    },
    /// Adds the next endpoint block inside an existing virtual Zigbee device.
    ZigbeeEndpointAdd {
        device_id: String,
    },
    /// Moves an existing endpoint block to another compatible virtual Zigbee device.
    ZigbeeEndpointMove {
        block_id: String,
        device_id: String,
    },
}

/// The shared I2C bus of the project («Шина I2C»).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct I2cTree {
    /// The project sets the bus (`[i2c]`); otherwise the board's default bus applies.
    pub set: bool,
    pub sda: i64,
    pub scl: i64,
    /// Blocks and expanders on the bus.
    pub users: Vec<String>,
    /// The board's pins that can carry the bus, in the words of the pin lists.
    pub pins: Vec<I2cPin>,
}

/// A pin of the board offered for the bus; a pin another block holds is marked taken.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct I2cPin {
    pub gpio: i64,
    pub text: String,
    pub free: bool,
}

pub fn i2c_tree(p: &Project, lib: &Library) -> I2cTree {
    let bus = p.config.i2c;
    let (sda, scl) = if bus.is_set() {
        (bus.sda, bus.scl)
    } else {
        BoardLayout::of_board(&p.config.board, lib.boards())
            .and_then(|layout| layout.default_bus())
            .unwrap_or((-1, -1))
    };
    let mut users: Vec<String> = p
        .logic
        .expanders
        .iter()
        .map(|e| format!("расширитель «{}»", e.id))
        .collect();
    users.extend(
        p.logic
            .blocks
            .iter()
            .filter(|b| {
                b.tag.is_none() && crab_core::project::I2C_BLOCKS.contains(&b.kind.as_str())
            })
            .map(|b| format!("«{}»", b.id)),
    );
    // Pins of the blocks on the bus are not taken by it: they are the bus itself.
    let others: Vec<crab_core::pins::PinUse> = pin_uses(&p.logic, lib)
        .into_iter()
        .filter(|u| !crab_core::project::I2C_BLOCKS.contains(&u.kind.as_str()))
        .collect();
    let pins = BoardLayout::of_board(&p.config.board, lib.boards())
        .map(|layout| {
            layout
                .pins()
                .iter()
                .filter(|pin| pin.fits(PinMode::In) && pin.fits(PinMode::Out))
                .map(|pin| {
                    let mut text = pin.title();
                    let notes = pin.notes();
                    if !notes.is_empty() {
                        text += &format!(" · {notes}");
                    }
                    let taken = others.iter().find(|u| u.gpio == pin.gpio);
                    if let Some(u) = taken {
                        text += &format!(" — занят: «{}»", u.block);
                    }
                    I2cPin {
                        gpio: pin.gpio,
                        text,
                        free: taken.is_none(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    I2cTree {
        set: bus.is_set(),
        sda,
        scl,
        users,
        pins,
    }
}

const DISPLAYS: [(&str, &str); 2] = [("oled", "+ OLED"), ("lcd", "+ LCD")];
const MENU: &str = "menu";

/// Menu blocks that belong to the display `display`.
fn menus_of(logic: &Logic, display: &str) -> Vec<String> {
    logic
        .blocks
        .iter()
        .filter(|b| b.kind == MENU && text_param(b, "display", "") == display)
        .map(|b| b.id.clone())
        .collect()
}

pub fn displays_tree(p: &Project, lib: &Library) -> Vec<DisplayGroup> {
    let logic = &p.logic;
    DISPLAYS
        .iter()
        .map(|(kind, caption)| DisplayGroup {
            kind: (*kind).to_owned(),
            caption: (*caption).to_owned(),
            displays: logic
                .blocks
                .iter()
                .filter(|b| b.kind == *kind)
                .map(|b| {
                    let def = lib.resolve(logic, b).map(|l| &l.def);
                    let model = b.params.get("model").or_else(|| {
                        def.and_then(|d| d.param("model"))
                            .and_then(|q| q.default.as_ref())
                    });
                    let label = def
                        .and_then(|d| d.param("model"))
                        .and_then(|q| q.choices.iter().find(|c| Some(&c.value) == model))
                        .map(|c| c.label.clone())
                        .unwrap_or_default();
                    DisplayItem {
                        row: row(p, b, format!("{} ({label})", b.id), ""),
                        menu: !menus_of(logic, &b.id).is_empty(),
                    }
                })
                .collect(),
        })
        .collect()
}

const MODBUS_ADD: [(&str, &str); 4] = [
    ("modbus_rtu_master", "+ RTU Master"),
    ("modbus_rtu_slave", "+ RTU Slave"),
    ("modbus_tcp_master", "+ TCP Master"),
    ("modbus_tcp_slave", "+ TCP Slave"),
];

const RADIO_ADD: [(&str, &str, &str); 3] = [
    (
        "lora_e220",
        "+ Модем",
        "Радиомодуль E220: в проекте он один (роль «master» или «slave» задаётся в его свойствах)",
    ),
    (
        "lora_point",
        "+ Slave",
        "Блок «LoRa: slave» на стороне master: команды slave и его ответы",
    ),
    (
        "lora_centre",
        "+ Master",
        "Блок «LoRa: master» на стороне slave: команды master и значения в ответ",
    ),
];

const NEW_TAG_TABLE: &str = "holding";
const DEFAULT_SLAVES: usize = 4;
const FIRST_UNIT: i64 = 1;

fn is_master(kind: &str) -> bool {
    matches!(kind, "modbus_rtu_master" | "modbus_tcp_master")
}

fn is_slave_role(kind: &str) -> bool {
    matches!(kind, "modbus_rtu_slave" | "modbus_tcp_slave")
}

fn text_param<'a>(b: &'a Block, name: &str, default: &'a str) -> &'a str {
    match b.params.get(name) {
        Some(ParamValue::Text(t)) => t.as_str(),
        _ => default,
    }
}

fn int_param(b: &Block, name: &str) -> Option<i64> {
    match b.params.get(name) {
        Some(ParamValue::Int(n)) => Some(*n),
        _ => None,
    }
}

fn row(p: &Project, b: &Block, caption: String, ty: &str) -> BlockRow {
    BlockRow {
        id: b.id.clone(),
        caption,
        ty: ty.to_owned(),
        placed: p.layout.blocks.contains_key(&b.id),
    }
}

/// An empty legacy format meant the editor had cleared the field, not a UART frame.
fn normalized_legacy_uart(config: &UartConfig) -> UartConfig {
    let mut config = config.clone();
    if config.format.trim().is_empty() {
        config.format = UartConfig::new(config.number).format;
    }
    config
}

/// Blocks of a kind that are not copies of a tag.
fn of_kind<'a>(logic: &'a Logic, kind: &'a str) -> impl Iterator<Item = &'a Block> + 'a {
    logic
        .blocks
        .iter()
        .filter(move |b| b.tag.is_none() && b.kind == kind)
}

pub fn uart_tree(p: &Project, lib: &Library) -> UartTree {
    let chip = BoardLayout::of_board(&p.config.board, lib.boards()).map(|l| l.chip());
    let mut numbers: Vec<u8> = chip.map_or(vec![1, 2], |c| chip_uarts(c).to_vec());
    // A UART set up for another board stays visible, so it can be switched off.
    for u in &p.config.uart {
        if !numbers.contains(&u.number) {
            numbers.push(u.number);
        }
    }
    let by_block = block_configs(&p.logic, lib);
    for (_, config) in &by_block {
        if config.number <= 2 && !numbers.contains(&config.number) {
            numbers.push(config.number);
        }
    }
    numbers.sort_unstable();
    let users = block_uarts(&p.logic, lib);
    let ports: Vec<UartItem> = numbers
        .into_iter()
        .map(|number| {
            let block = by_block
                .iter()
                .find(|(_, u)| u.number == number)
                .map(|(id, _)| id.clone());
            let missing = chip.is_some_and(|c| !chip_uarts(c).contains(&number));
            let pullable = !missing
                && block.is_none()
                && (1..=2).contains(&number)
                && p.config.uart.iter().any(|u| u.number == number)
                && !users
                    .iter()
                    .any(|u| u.number == number && u.access == UartAccess::Exclusive);
            let control = users
                .iter()
                .find(|u| u.number == number && u.access == UartAccess::Control)
                .map(|u| u.block.clone());
            UartItem {
                number,
                pullable,
                control,
                config: p
                    .config
                    .uart
                    .iter()
                    .find(|u| u.number == number)
                    .cloned()
                    .or_else(|| {
                        by_block
                            .iter()
                            .find(|(_, u)| u.number == number)
                            .map(|(_, u)| normalized_legacy_uart(u))
                    }),
                users: users
                    .iter()
                    .filter(|u| {
                        u.number == number
                            && !matches!(u.access, UartAccess::Config | UartAccess::Control)
                    })
                    .map(|u| u.block.clone())
                    .collect(),
                block,
                missing,
            }
        })
        .collect();
    let blocks = |kind: &str| -> Vec<BlockRow> {
        of_kind(&p.logic, kind)
            .map(|b| row(p, b, b.id.clone(), ""))
            .collect()
    };
    let read_ports: Vec<_> = ports
        .iter()
        .filter(|p| !p.missing && p.config.is_some() && (1..=2).contains(&p.number))
        .map(|p| (i64::from(p.number), p.number))
        .chain([(-1, crab_core::uart::USB)])
        .filter(|&(_, number)| {
            !users.iter().any(|u| {
                u.number == number && matches!(u.access, UartAccess::Read | UartAccess::Exclusive)
            })
        })
        .map(|(port, _)| port)
        .collect();
    let reads = of_kind(&p.logic, "uart_read")
        .map(|b| {
            let caption = users.iter().find(|u| u.block == b.id).map_or_else(
                || b.id.clone(),
                |u| format!("{} · {}", b.id, crab_core::uart::port_name(u.number)),
            );
            row(p, b, caption, "")
        })
        .collect();
    UartTree {
        ports,
        reads,
        sends: blocks("uart_send"),
        can_add_read: !read_ports.is_empty(),
        read_ports,
    }
}

fn conflict_mentions(conflict: &ModbusConflict, id: &str) -> bool {
    match conflict {
        ModbusConflict::Overlap { first, second, .. } => first == id || second == id,
        ModbusConflict::BadKind { id: bad, .. } => bad == id,
    }
}

fn conflict_message(conflict: &ModbusConflict) -> String {
    match conflict {
        ModbusConflict::Overlap {
            table,
            first,
            second,
            address,
            ..
        } => format!(
            "Modbus: теги «{first}» и «{second}» пересекаются в таблице {table} (адрес {address})"
        ),
        ModbusConflict::BadKind { id, table, kind } => {
            format!("Modbus: тег «{id}»: тип {kind} не подходит таблице {table}")
        }
    }
}

fn direction_caption(direction: TagDirection) -> &'static str {
    match direction {
        TagDirection::Read => "читает",
        TagDirection::Write => "пишет",
        TagDirection::Both => "читает и пишет!",
        TagDirection::None => "не подключён",
    }
}

fn table_caption(table: &str) -> &str {
    match table {
        "holding" => "Holding",
        "input" => "Input",
        "coil" => "Coil",
        "discrete" => "Discrete",
        other => other,
    }
}

fn tags(p: &Project, owner: &str, conflicts: &[ModbusConflict]) -> Vec<TagItem> {
    let logic = &p.logic;
    logic
        .modbus_tags_of(owner)
        .into_iter()
        .filter_map(|slot| logic.block(&slot.id).filter(|b| b.tag.is_none()))
        .map(|b| {
            let table = text_param(b, "table", NEW_TAG_TABLE);
            let kind = text_param(b, "kind", "int");
            let reg = int_param(b, "reg").unwrap_or(0);
            let size = if matches!(table, "coil" | "discrete") {
                "1 бит".to_owned()
            } else {
                format!("{} рег.", slot_size(table, kind))
            };
            let caption = format!(
                "{} · {} {kind} {reg} · {size} · {}",
                b.id,
                table_caption(table),
                direction_caption(logic.modbus_tag_direction(&b.id)),
            );
            let ty = match kind {
                "bool" | "float" => kind,
                _ => "int",
            };
            TagItem {
                row: row(p, b, caption, ty),
                conflicts: conflicts
                    .iter()
                    .filter(|c| conflict_mentions(c, &b.id))
                    .map(conflict_message)
                    .collect(),
            }
        })
        .collect()
}

fn slave_limit(master: &Block) -> usize {
    int_param(master, "slaves")
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(DEFAULT_SLAVES)
}

pub fn modbus_tree(p: &Project, lib: &Library) -> Vec<RoleGroup> {
    let logic = &p.logic;
    let conflicts = logic.modbus_conflicts();
    MODBUS_ADD
        .iter()
        .map(|(kind, caption)| {
            let info = lib.get(kind).map(|l| &l.def.info);
            let blocks = of_kind(logic, kind)
                .map(|b| {
                    let master = is_master(kind);
                    let devices = master.then(|| {
                        logic
                            .modbus_devices(&b.id)
                            .into_iter()
                            .map(|d| {
                                let unit = int_param(d, "unit").unwrap_or(FIRST_UNIT);
                                let mut caption = format!("{} · Unit {unit}", d.id);
                                if *kind == "modbus_tcp_master" {
                                    let ip = text_param(d, "ip", "");
                                    let port = int_param(d, "port").unwrap_or(0);
                                    if !ip.is_empty() {
                                        caption.push_str(&format!(" · {ip}"));
                                    }
                                    if port != 0 {
                                        caption.push_str(&format!(":{port}"));
                                    }
                                }
                                DeviceItem {
                                    id: d.id.clone(),
                                    caption,
                                    tags: tags(p, &d.id, &conflicts),
                                }
                            })
                            .collect::<Vec<_>>()
                    });
                    RoleBlock {
                        row: row(p, b, b.id.clone(), ""),
                        full: master && logic.modbus_devices(&b.id).len() >= slave_limit(b),
                        devices,
                        tags: if master {
                            Vec::new()
                        } else {
                            tags(p, &b.id, &conflicts)
                        },
                    }
                })
                .collect();
            RoleGroup {
                kind: (*kind).to_owned(),
                caption: (*caption).to_owned(),
                hint: info.map_or_else(String::new, |i| i.description.clone()),
                can_add: !info.is_some_and(|i| i.single)
                    || !logic.blocks.iter().any(|b| b.kind == *kind),
                blocks,
            }
        })
        .collect()
}

pub fn radio_tree(p: &Project) -> Vec<RoleGroup> {
    let logic = &p.logic;
    let modem = logic.blocks.iter().any(|b| b.kind == "lora_e220");
    RADIO_ADD
        .iter()
        .map(|(kind, caption, hint)| RoleGroup {
            kind: (*kind).to_owned(),
            caption: (*caption).to_owned(),
            hint: (*hint).to_owned(),
            can_add: *kind != "lora_e220" || !modem,
            blocks: of_kind(logic, kind)
                .map(|b| RoleBlock {
                    row: row(p, b, b.id.clone(), ""),
                    devices: None,
                    full: false,
                    tags: Vec::new(),
                })
                .collect(),
        })
        .collect()
}

fn next_unit(logic: &Logic, master: &str) -> i64 {
    let used: Vec<i64> = logic
        .modbus_devices(master)
        .iter()
        .filter_map(|d| int_param(d, "unit"))
        .collect();
    (FIRST_UNIT..)
        .find(|u| !used.contains(u))
        .unwrap_or(FIRST_UNIT)
}

fn free_tag_id(logic: &Logic, reg: u16) -> String {
    let base = format!("reg_{reg}");
    if logic.block(&base).is_none() {
        return base;
    }
    (2..)
        .map(|n| format!("{base}_{n}"))
        .find(|id| logic.block(id).is_none())
        .expect("infinite range")
}

/// Ids removed with `id`, the block first: a master takes its devices; a master, a device and a
/// slave role take the tags of each, a tag its copies.
fn cascade_ids(logic: &Logic, id: &str) -> Vec<String> {
    let Some(block) = logic.block(id) else {
        return vec![id.to_owned()];
    };
    // A display's menus and screen widgets go with it in `Project::remove_block`.
    let mut ids = vec![id.to_owned()];
    let owners: Vec<String> = if is_master(&block.kind) {
        let devices: Vec<String> = logic
            .modbus_devices(id)
            .iter()
            .map(|d| d.id.clone())
            .collect();
        ids.extend(devices.iter().cloned());
        std::iter::once(id.to_owned()).chain(devices).collect()
    } else if block.kind == "modbus_device" || is_slave_role(&block.kind) {
        vec![id.to_owned()]
    } else {
        return ids;
    };
    for owner in &owners {
        for slot in logic.modbus_tags_of(owner) {
            ids.extend(logic.tag_copies(&slot.id).map(str::to_owned));
            ids.push(slot.id);
        }
    }
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    ids
}

/// Adds a block that waits in the tree (no place on a sheet); returns its id.
fn add_waiting(p: &mut Project, lib: &Library, kind: &str) -> Result<String, String> {
    let pos = p.free_position(1);
    let id = p.add_block(lib, kind, pos).map_err(|e| e.to_string())?;
    p.layout.blocks.remove(&id);
    Ok(id)
}

pub fn apply(p: &mut Project, lib: &Library, edit: &BusEdit) -> Result<(), String> {
    let set = |p: &mut Project, id: &str, name: &str, value: ParamValue| {
        p.set_param(lib, id, name, Some(value))
            .map_err(|e| e.to_string())
    };
    match edit {
        BusEdit::UartToggle { number, on } => {
            let uarts = &mut p.config.uart;
            match (*on, uarts.iter().position(|u| u.number == *number)) {
                (true, None) => uarts.push(UartConfig::new(*number)),
                (false, Some(i)) => {
                    uarts.remove(i);
                }
                _ => {}
            }
            uarts.sort_by_key(|u| u.number);
            Ok(())
        }
        BusEdit::UartReadAdd { port } => {
            if !uart_tree(p, lib).read_ports.contains(port) {
                return Err("Порт для чтения недоступен или уже занят".into());
            }
            let id = add_waiting(p, lib, "uart_read")?;
            set(p, &id, "port", ParamValue::Int(*port))
        }
        BusEdit::UartPlace {
            number,
            sheet,
            x,
            y,
        } => {
            let item = uart_tree(p, lib)
                .ports
                .into_iter()
                .find(|u| u.number == *number)
                .filter(|u| u.pullable)
                .ok_or_else(|| format!("UART{number} не включён или недоступен для управления"))?;
            let pos = BlockPos {
                sheet: *sheet,
                x: *x,
                y: *y,
            };
            if let Some(id) = item.control {
                p.move_block(&id, pos).map_err(|e| e.to_string())?;
            } else {
                let id = p
                    .add_block(lib, "uart_control", pos)
                    .map_err(|e| e.to_string())?;
                set(p, &id, "port", ParamValue::Int(i64::from(*number)))?;
            }
            Ok(())
        }
        BusEdit::I2cSet { sda, scl } => {
            if *sda < 0 || *scl < 0 || sda == scl {
                return Err("шина I2C: SDA и SCL должны быть разными выводами платы".into());
            }
            p.config.i2c = crab_core::project::I2cConfig {
                sda: *sda,
                scl: *scl,
            };
            Ok(())
        }
        BusEdit::I2cClear => {
            p.config.i2c = crab_core::project::I2cConfig::default();
            Ok(())
        }
        BusEdit::UartSet { config } => {
            let u = p
                .config
                .uart
                .iter_mut()
                .find(|u| u.number == config.number)
                .ok_or_else(|| format!("UART{} не включён", config.number))?;
            *u = config.clone();
            Ok(())
        }
        BusEdit::UartMigrate { config } => {
            let legacy: Vec<_> = block_configs(&p.logic, lib)
                .into_iter()
                .filter(|(_, u)| u.number == config.number)
                .collect();
            let (_, first) = legacy.first().ok_or("Старая настройка UART не найдена")?;
            if config.frame().is_none() {
                return Err("Укажи допустимый формат UART, например 8N1".to_owned());
            }
            let original = normalized_legacy_uart(first);
            let project_config = p.config.uart.iter().find(|u| u.number == config.number);
            if legacy
                .iter()
                .any(|(_, u)| normalized_legacy_uart(u) != original)
                || project_config.is_some_and(|u| *u != original)
            {
                return Err(format!(
                    "Настройки UART{} различаются. Сначала устрани конфликт настроек.",
                    config.number
                ));
            }
            for (id, _) in &legacy {
                let pure_settings = p.logic.block(id).is_some_and(|block| {
                    block.kind == "uart_config"
                        && !matches!(block.params.get("runtime"), Some(ParamValue::Bool(true)))
                }) && !p
                    .logic
                    .links
                    .iter()
                    .any(|link| link.from.block == *id || link.to.block == *id)
                    && !p
                        .logic
                        .order
                        .iter()
                        .any(|link| link.before == *id || link.after == *id);
                if !pure_settings {
                    return Err(format!("Блок <{id}> используется схемой. Настройки UART не перенесены, связи сохранены."));
                }
            }
            for (id, _) in legacy {
                p.remove_block(&id).map_err(|e| e.to_string())?;
            }
            p.config.uart.retain(|u| u.number != config.number);
            p.config.uart.push(config.clone());
            p.config.uart.sort_by_key(|u| u.number);
            Ok(())
        }
        BusEdit::Add { kind } => {
            if kind == "uart_read" {
                let port = uart_tree(p, lib)
                    .read_ports
                    .into_iter()
                    .next()
                    .ok_or("Нет свободных портов для чтения UART")?;
                return apply(p, lib, &BusEdit::UartReadAdd { port });
            }
            if crab_core::project::ZIGBEE_KINDS.contains(&kind.as_str()) {
                if !p.has_zigbee_controller() || !p.zigbee_enabled() {
                    return Err("Сначала включи Zigbee в разделе «Сеть» для ESP32-C6".into());
                }
                if kind == "zigbee_sensor_probe" {
                    if !p.logic.blocks.iter().any(|b| b.kind == "zigbee_join") {
                        return Err("Сначала добавь блок подключения к сети Zigbee".into());
                    }
                    let used: HashSet<_> = p
                        .logic
                        .blocks
                        .iter()
                        .filter(|b| b.kind == "zigbee_sensor_probe")
                        .map(sensor_profile_slot)
                        .collect();
                    let (profile, slot) = [(0, 1), (1, 1), (2, 1), (0, 2), (1, 2), (2, 2)]
                        .into_iter()
                        .find(|p| !used.contains(p))
                        .ok_or("Все шесть мест для датчиков Zigbee заняты")?;
                    let id = add_waiting(p, lib, kind)?;
                    set(p, &id, "profile", ParamValue::Int(profile))?;
                    set(p, &id, "slot", ParamValue::Int(slot))?;
                    return Ok(());
                }
                if kind == "zigbee_on_off" {
                    if !p.logic.blocks.iter().any(|b| b.kind == "zigbee_join") {
                        return Err("Сначала добавь блок подключения к сети Zigbee".into());
                    }
                    let used: HashSet<(i64, i64)> = p
                        .logic
                        .blocks
                        .iter()
                        .filter(|b| b.kind == "zigbee_on_off")
                        .map(|b| {
                            let dk = match b.params.get("device_kind") {
                                Some(ParamValue::Int(v)) => *v,
                                _ => 0,
                            };
                            let ep = match b.params.get("endpoint") {
                                Some(ParamValue::Int(v)) => *v,
                                _ => 1,
                            };
                            (dk, ep)
                        })
                        .collect();
                    let next_ep = (1..=16)
                        .find(|ep| !used.contains(&(0, *ep)))
                        .ok_or("Все 16 Endpoint для лампочек Zigbee заняты")?;
                    let id = add_waiting(p, lib, kind)?;
                    set(p, &id, "device_kind", ParamValue::Int(0))?;
                    set(p, &id, "endpoint", ParamValue::Int(next_ep))?;
                    return Ok(());
                }
                if p.logic.blocks.iter().any(|b| b.kind == *kind) {
                    return Err("Такой блок Zigbee уже есть".into());
                }
                return add_waiting(p, lib, kind).map(drop);
            }
            let known = DISPLAYS.iter().any(|(k, _)| k == kind)
                || crab_core::project::MODBUS_KINDS.contains(&kind.as_str())
                || crab_core::project::RADIO_KINDS.contains(&kind.as_str())
                || crab_core::project::UART_KINDS.contains(&kind.as_str());
            if !known {
                return Err(format!("«{kind}» не добавляется из дерева"));
            }
            if matches!(kind.as_str(), "modbus_tcp_master" | "modbus_tcp_slave") {
                let wifi = p.logic.blocks.iter().any(|b| b.kind == "wifi");
                let ethernet = p.logic.blocks.iter().any(|b| b.kind == "ethernet");
                if !wifi && !ethernet {
                    return Err("Для Modbus TCP включите Wi-Fi или Ethernet".to_owned());
                }
                let id = add_waiting(p, lib, kind)?;
                if !wifi {
                    p.set_param(
                        lib,
                        &id,
                        "net",
                        Some(ParamValue::Text("ethernet".to_owned())),
                    )
                    .map_err(|e| e.to_string())?;
                }
                return Ok(());
            }
            add_waiting(p, lib, kind).map(drop)
        }
        BusEdit::AddDevice { master } => {
            let block = p
                .logic
                .block(master)
                .filter(|b| is_master(&b.kind))
                .ok_or_else(|| format!("«{master}» — не master Modbus"))?;
            if p.logic.modbus_devices(master).len() >= slave_limit(block) {
                return Err(
                    "Лимит slave у этого master исчерпан: поднимите «Макс. slave» в его настройках"
                        .to_owned(),
                );
            }
            let unit = next_unit(&p.logic, master);
            let id = add_waiting(p, lib, "modbus_device")?;
            set(p, &id, "master", ParamValue::Text(master.clone()))?;
            set(p, &id, "unit", ParamValue::Int(unit))
        }
        BusEdit::AddTag { owner } => {
            let ok = p
                .logic
                .block(owner)
                .is_some_and(|b| b.kind == "modbus_device" || is_slave_role(&b.kind));
            if !ok {
                return Err(format!("«{owner}» не держит теги Modbus"));
            }
            let reg = p.logic.modbus_next_free(owner, NEW_TAG_TABLE);
            let id = free_tag_id(&p.logic, reg);
            let auto = add_waiting(p, lib, "modbus_tag")?;
            set(p, &auto, "device", ParamValue::Text(owner.clone()))?;
            set(
                p,
                &auto,
                "table",
                ParamValue::Text(NEW_TAG_TABLE.to_owned()),
            )?;
            set(p, &auto, "kind", ParamValue::Text("int".to_owned()))?;
            set(p, &auto, "reg", ParamValue::Int(i64::from(reg)))?;
            p.rename_block(&auto, &id).map_err(|e| e.to_string())
        }
        BusEdit::DisplayMenu { display, on } => {
            if !p
                .logic
                .block(display)
                .is_some_and(|b| DISPLAYS.iter().any(|(k, _)| *k == b.kind))
            {
                return Err(format!("«{display}» — не дисплей"));
            }
            let menus = menus_of(&p.logic, display);
            if !*on {
                return menus
                    .iter()
                    .try_for_each(|id| p.remove_block(id))
                    .map_err(|e| e.to_string());
            }
            if !menus.is_empty() {
                return Ok(());
            }
            // The menu stands on the sheet of its display, below its lowest block.
            let sheet = p.layout.blocks.get(display).map_or(1, |pos| pos.sheet);
            let bottom = p
                .layout
                .blocks
                .values()
                .filter(|pos| pos.sheet == sheet)
                .map(|pos| pos.y + 80)
                .fold(0, i32::max);
            let pos = crab_core::BlockPos {
                sheet,
                x: 40,
                y: bottom + 20,
            };
            let id = p.add_block(lib, MENU, pos).map_err(|e| e.to_string())?;
            set(p, &id, "display", ParamValue::Text(display.clone()))
        }
        BusEdit::ZigbeeDeviceAdd { kind, name } => {
            if !p.has_zigbee_controller() || !p.zigbee_enabled() {
                return Err("Сначала включи Zigbee в разделе «Радио» для ESP32-C6".into());
            }
            if !p.logic.blocks.iter().any(|b| b.kind == "zigbee_join") {
                return Err("Сначала добавь блок подключения к сети Zigbee".into());
            }
            if !matches!(
                kind.as_str(),
                "light"
                    | "plug"
                    | "temp"
                    | "dimmer"
                    | "color_light"
                    | "plug_meter"
                    | "motion"
                    | "contact"
                    | "illuminance"
                    | "thermostat"
                    | "switch"
                    | "button"
                    | "relay"
                    | "meter"
            ) {
                return Err(format!("Неизвестный тип виртуального устройства: «{kind}»"));
            }
            let used_slots: HashSet<u8> = p.config.zigbee_device.iter().map(|d| d.slot).collect();
            let slot = (0u8..4)
                .find(|s| !used_slots.contains(s))
                .ok_or("Достигнут лимит: не более 4 виртуальных устройств Zigbee")?;
            let mut n = 1usize;
            let id = loop {
                let candidate = format!("zb_dev_{n}");
                if !p.config.zigbee_device.iter().any(|d| d.id == candidate) {
                    break candidate;
                }
                n += 1;
            };
            let default_name = match kind.as_str() {
                "light" => format!("Свет {}", slot + 1),
                "plug" => format!("Розетки {}", slot + 1),
                "temp" => format!("Климат {}", slot + 1),
                "dimmer" => format!("Диммер {}", slot + 1),
                "color_light" => format!("RGB лампа {}", slot + 1),
                "plug_meter" => format!("Розетка Вт {}", slot + 1),
                "motion" => format!("Движение {}", slot + 1),
                "contact" => format!("Открытие {}", slot + 1),
                "illuminance" => format!("Освещённость {}", slot + 1),
                "thermostat" => format!("Термостат {}", slot + 1),
                "switch" => format!("Выключатель {}", slot + 1),
                "button" => format!("Кнопка {}", slot + 1),
                "relay" => format!("Реле {}", slot + 1),
                "meter" => format!("Счётчик {}", slot + 1),
                _ => format!("Устройство {}", slot + 1),
            };
            let trimmed = name.trim();
            let final_name = if trimmed.is_empty() {
                default_name
            } else {
                trimmed.to_owned()
            };
            p.config
                .zigbee_device
                .push(crab_core::project::ZigbeeVirtualDevice {
                    id,
                    name: final_name,
                    slot,
                    kind: kind.clone(),
                });
            Ok(())
        }
        BusEdit::ZigbeeDeviceRemove { id } => {
            let before = p.config.zigbee_device.len();
            p.config.zigbee_device.retain(|d| d.id != *id);
            if p.config.zigbee_device.len() == before {
                return Err(format!("Нет виртуального устройства «{id}»"));
            }
            let children: Vec<String> = p
                .logic
                .blocks
                .iter()
                .filter(|b| {
                    matches!(b.kind.as_str(), "zigbee_on_off" | "zigbee_sensor_probe")
                        && matches!(b.params.get("device"), Some(ParamValue::Text(v)) if v == id)
                })
                .map(|b| b.id.clone())
                .collect();
            children
                .iter()
                .try_for_each(|bid| p.remove_block(bid))
                .map_err(|e| e.to_string())
        }
        BusEdit::ZigbeeEndpointAdd { device_id } => {
            if !p.has_zigbee_controller() || !p.zigbee_enabled() {
                return Err("Сначала включи Zigbee в разделе «Радио» для ESP32-C6".into());
            }
            let dev = p
                .config
                .zigbee_device
                .iter()
                .find(|d| d.id == *device_id)
                .cloned()
                .ok_or_else(|| format!("Нет виртуального устройства «{device_id}»"))?;
            let (block_kind, device_kind_param, profile_param) = match dev.kind.as_str() {
                "light" => ("zigbee_on_off", Some(0), None),
                "plug" => ("zigbee_on_off", Some(1), None),
                "dimmer" => ("zigbee_on_off", Some(2), None),
                "color_light" => ("zigbee_on_off", Some(3), None),
                "plug_meter" => ("zigbee_on_off", Some(4), None),
                "switch" => ("zigbee_on_off", Some(5), None),
                "relay" => ("zigbee_on_off", Some(6), None),
                "temp" => ("zigbee_sensor_probe", None, Some(0)),
                "contact" => ("zigbee_sensor_probe", None, Some(1)),
                "motion" => ("zigbee_sensor_probe", None, Some(2)),
                "illuminance" => ("zigbee_sensor_probe", None, Some(3)),
                "thermostat" => ("zigbee_sensor_probe", None, Some(4)),
                "button" => ("zigbee_sensor_probe", None, Some(5)),
                "meter" => ("zigbee_sensor_probe", None, Some(6)),
                _ => return Err(format!("Неизвестный тип устройства: «{}»", dev.kind)),
            };
            let used_eps: HashSet<i64> = p
                .logic
                .blocks
                .iter()
                .filter(|b| {
                    matches!(b.kind.as_str(), "zigbee_on_off" | "zigbee_sensor_probe")
                        && matches!(b.params.get("device"), Some(ParamValue::Text(v)) if v == device_id)
                })
                .filter_map(|b| match b.params.get("endpoint").or_else(|| b.params.get("slot")) {
                    Some(ParamValue::Int(v)) => Some(*v),
                    _ => None,
                })
                .collect();
            let next_ep = (1i64..=16)
                .find(|ep| !used_eps.contains(ep))
                .ok_or("Все 16 Endpoint для этого устройства заняты")?;
            let bid = add_waiting(p, lib, block_kind)?;
            set(p, &bid, "device", ParamValue::Text(device_id.clone()))?;
            if let Some(dk) = device_kind_param {
                set(p, &bid, "device_kind", ParamValue::Int(dk))?;
            } else if let Some(prof) = profile_param {
                set(p, &bid, "profile", ParamValue::Int(prof))?;
            }
            set(p, &bid, "endpoint", ParamValue::Int(next_ep))?;
            Ok(())
        }
        BusEdit::ZigbeeEndpointMove {
            block_id,
            device_id,
        } => {
            let block = p
                .logic
                .block(block_id)
                .cloned()
                .ok_or_else(|| format!("Нет блока «{block_id}»"))?;
            let dev = p
                .config
                .zigbee_device
                .iter()
                .find(|d| d.id == *device_id)
                .cloned()
                .ok_or_else(|| format!("Нет виртуального устройства «{device_id}»"))?;
            let compatible = matches!(
                (block.kind.as_str(), dev.kind.as_str()),
                (
                    "zigbee_on_off",
                    "light" | "plug" | "dimmer" | "color_light" | "plug_meter" | "switch" | "relay"
                ) | (
                    "zigbee_sensor_probe",
                    "temp"
                        | "motion"
                        | "contact"
                        | "illuminance"
                        | "thermostat"
                        | "button"
                        | "meter"
                )
            );
            if !compatible {
                return Err(
                    "Категория целевого устройства несовместима с этим типом Endpoint".into(),
                );
            }
            let used_eps: HashSet<i64> = p
                .logic
                .blocks
                .iter()
                .filter(|b| {
                    b.id != *block_id
                        && matches!(b.kind.as_str(), "zigbee_on_off" | "zigbee_sensor_probe")
                        && matches!(b.params.get("device"), Some(ParamValue::Text(v)) if v == device_id)
                })
                .filter_map(|b| match b.params.get("endpoint").or_else(|| b.params.get("slot")) {
                    Some(ParamValue::Int(v)) => Some(*v),
                    _ => None,
                })
                .collect();
            let next_ep = (1i64..=16)
                .find(|ep| !used_eps.contains(ep))
                .ok_or("Все 16 Endpoint для целевого устройства заняты")?;
            set(p, block_id, "device", ParamValue::Text(device_id.clone()))?;
            if block.kind == "zigbee_on_off" {
                let current_dk = match block.params.get("device_kind") {
                    Some(ParamValue::Int(v)) => *v,
                    _ => 0,
                };
                let dk = match dev.kind.as_str() {
                    "plug" => 1,
                    "plug_meter" => 4,
                    "switch" => 5,
                    "relay" => 6,
                    "light" | "dimmer" | "color_light" if matches!(current_dk, 0 | 2 | 3) => {
                        current_dk
                    }
                    "dimmer" => 2,
                    "color_light" => 3,
                    _ => 0,
                };
                set(p, block_id, "device_kind", ParamValue::Int(dk))?;
            } else {
                let prof = match dev.kind.as_str() {
                    "contact" => 1,
                    "motion" => 2,
                    "illuminance" => 3,
                    "thermostat" => 4,
                    "button" => 5,
                    "meter" => 6,
                    _ => 0,
                };
                set(p, block_id, "profile", ParamValue::Int(prof))?;
            }
            set(p, block_id, "endpoint", ParamValue::Int(next_ep))?;
            Ok(())
        }
        BusEdit::Remove { id } => {
            if p.logic
                .block(id)
                .is_some_and(|block| block.kind == "zigbee_join")
                && p.logic
                    .blocks
                    .iter()
                    .any(|b| matches!(b.kind.as_str(), "zigbee_on_off" | "zigbee_sensor_probe"))
            {
                return Err("Сначала удали зависимые блоки Zigbee: Вкл/Выкл и датчики".into());
            }
            if p.logic.block(id).is_none() {
                return Err(format!("нет блока «{id}»"));
            }
            cascade_ids(&p.logic, id)
                .iter()
                .try_for_each(|x| p.remove_block(x))
                .map_err(|e| e.to_string())
        }
    }
}
