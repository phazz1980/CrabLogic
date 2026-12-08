//! The power sheets: feed, breakers, contactors, motors and loads on mains, laid out in columns.
//!
//! Every device feeds at most one other (`load`), so under the feed the circuits are chains. A
//! chain stands in one column, one device per row. A chain longer than the sheet holds is cut into
//! segments; the cut is marked on both sides with where the chain goes on (`next: -K1 3.B2`) and
//! where it comes from. Columns are filled sheet after sheet: first the beginnings of all chains
//! (they hang on the buses of the feed), then the continuations, so a continuation never stands
//! between a bus and the column it feeds.

use std::collections::HashMap;

use crab_core::panel_layout::label_key;
use crab_core::{bus_key, symbol_key, Device, DeviceKind, Panel, PanelLayout, SheetId, Supply};

use crate::bus::{self, Elsewhere};
use crate::canvas::{Align, Canvas, DOT, EARTH, INK, TEXT, TEXT_S, THICK, WEAK};
use crate::control::{draw_hand, note_terminals, DrawnWires, Hand, Pins, Rail, Rails, Refs};
use crate::doc::{Format, Page, Sheet};
use crate::error::Error;
use crate::lang::Lang;
use crate::nets::{
    changeover_nc, in_pin, is_relay_contact, mains, out_pin, Nets, Pin, Wire, WireClass, BUS,
    EXTERNAL,
};
use crate::route;
use crate::scene::{Dir, End, ItemKind, Port};
use crate::symbols::{
    column_width, contacts_x, draw_device, draw_earth, draw_earth_up, draw_run_rows, AuxNote,
    Geometry, LineCut, LineRun, Notes, HEIGHT, POLE, RUN_STEP,
};
use crate::xref::{TerminalXrefs, Xref, Xrefs};

/// Distance between the buses of the conductors below the feed.
const BUS_STEP: f32 = 20.0;
/// Rows are at most this far apart, and never closer than `MIN_PITCH`.
const MAX_PITCH: f32 = 140.0;
const MIN_PITCH: f32 = 110.0;
/// Free space kept below the lowest device for the earth bus.
const EARTH_ROOM: f32 = 70.0;
/// The most power sheets a line carried on by hand can add to the ones the devices need.
pub const MAX_EXTRA: usize = 20;
/// Length of the stubs that mark a cut of a chain.
const STUB: f32 = 40.0;
/// The most devices that stand across the lines at their entry.
const MAX_INPUT: usize = 3;
/// Distance of the entry of the lines (where their names are) from the lower edge of the frame.
const ENTRY_ROOM: f32 = 60.0;
/// Distance between devices across the entering lines, top to top.
const INPUT_PITCH: f32 = 100.0;
/// A wire between the entry and the first device across the lines, and the like.
const INPUT_GAP: f32 = 30.0;
/// Contact height of the devices across the lines (`symbols::CONTACT_H`).
const INPUT_H: f32 = 50.0;
/// The last line of a column caption stands this far above the bottom of the body (as on the
/// control sheets).
const CAPTION_DY: f32 = 30.0;
/// Pitch of the lines of a column caption.
const CAPTION_LINE_H: f32 = 14.0;
/// Longest text of a column caption on one line; a longer one is wrapped to two lines.
const CAPTION_CHARS: usize = 14;
/// The most lines a column caption takes.
const CAPTION_MAX_LINES: usize = 3;

/// Name of the bus of the conductor `k`: after the standard (7.4.5) the mains are `L1`, `L2`, `L3`,
/// `N` and the direct-current ones `L+`, `M`.
fn bus_label(supply: crab_core::Supply, k: usize) -> String {
    let name = mains(supply)[k];
    match (supply, name) {
        (crab_core::Supply::Dc24, "+24V") => "L+".to_owned(),
        (crab_core::Supply::Dc24, "0V") => "M".to_owned(),
        _ => name.to_owned(),
    }
}

/// Name of the conductor of pole `k` of device `id`: the one the device takes (`nets.conductors`),
/// else the mains line `k`.
fn pole_name<'a>(nets: &'a Nets, supply: Supply, id: &str, k: usize) -> Option<&'a str> {
    match nets.conductors.get(id).and_then(|c| c.get(k)) {
        Some(name) => Some(name.as_str()),
        None => mains(supply).get(k).copied(),
    }
}

/// Bus line of pole `k` of device `id`: the place of its conductor among the mains. `k` itself when
/// the device has no conductors of its own, or its conductor is not one of the mains.
fn line_of(nets: &Nets, supply: Supply, id: &str, k: usize) -> usize {
    pole_name(nets, supply, id, k)
        .and_then(|name| mains(supply).iter().position(|line| *line == name))
        .unwrap_or(k)
}

/// Pole of device `id` that takes the conductor `name`; `k` when the device has no such conductor.
fn pole_of(nets: &Nets, id: &str, name: &str, k: usize) -> usize {
    nets.conductors
        .get(id)
        .and_then(|c| c.iter().position(|x| x == name))
        .unwrap_or(k)
}

/// The supply written in the short form of the standard: `1N ~ 50 Гц 230 В`.
fn supply_mark(supply: crab_core::Supply, lang: Lang) -> &'static str {
    match supply {
        crab_core::Supply::Ac230 => lang.pick("1N ~ 50 Гц 230 В", "1N ~ 50 Hz 230 V"),
        crab_core::Supply::Ac400 => lang.pick("3PEN ~ 50 Гц 400/230 В", "3PEN ~ 50 Hz 400/230 V"),
        crab_core::Supply::Dc24 => lang.pick("= 24 В", "= 24 V"),
    }
}

/// What feeds a device: the device (or the feed) and the wires, one per conductor.
struct Edge<'a> {
    parent: &'a str,
    wires: Vec<&'a Wire>,
}

/// Where a device stands: the sheet (counted from the first power sheet), the column and the row.
#[derive(Clone, Copy)]
struct Slot {
    page: usize,
    col: usize,
    row: usize,
    /// The device stands across the entering lines at the left of the first sheet, not in a column.
    input: bool,
}

/// Geometry shared by all the sheets.
struct Grid {
    page: Page,
    x0: f32,
    col_w: f32,
    first_row: f32,
    pitch: f32,
    /// Where the lines of the feed come in, at the lower edge of the first sheet.
    entry_y: f32,
}

impl Grid {
    fn left(&self, col: usize) -> f32 {
        self.x0 + col as f32 * self.col_w
    }

    fn top(&self, row: usize) -> f32 {
        self.first_row + row as f32 * self.pitch
    }

    /// Top of the device `row` of the stack across the entering lines (the first one is lowest).
    fn input_top(&self, row: usize) -> f32 {
        self.entry_y - INPUT_GAP - INPUT_H - row as f32 * INPUT_PITCH
    }

    /// Where the symbol in `slot` stands once the manual `shift` is applied; it stays inside the
    /// frame of the sheet.
    fn place(&self, slot: Slot, (dx, dy): (f32, f32)) -> (f32, f32) {
        let top = if slot.input {
            self.input_top(slot.row)
        } else {
            self.top(slot.row)
        };
        (self.left(slot.col) + dx, top + dy)
    }

    /// Zone of the contacts of the device in `slot`.
    fn zone(&self, slot: Slot, shift: (f32, f32)) -> String {
        let (x, y) = self.place(slot, shift);
        self.page.zone(contacts_x(x), y + 50.0)
    }
}

/// The power sheets of the panel; none if the panel has no power circuits.
///
/// The first sheet is number `first_sheet`; `coils` says where the coils of the contactors and
/// relays and the auxiliary contacts are drawn (for the references under them). Returns the sheets,
/// the place of every device drawn on them (the contacts of a device), and the places of the coils
/// and auxiliary contacts put on these sheets by hand.
#[allow(clippy::too_many_arguments)]
pub fn power_sheets(
    panel: &Panel,
    layout: &PanelLayout,
    nets: &Nets,
    lang: Lang,
    first_sheet: usize,
    coils: &Xrefs,
    terminals: &TerminalXrefs,
    general: Option<&DrawnWires>,
    page: &Page,
) -> Result<(Vec<Sheet>, Xrefs, Xrefs, TerminalXrefs), Error> {
    let n = mains(panel.supply).len();
    let feed = panel.devices.iter().find(|d| d.kind == DeviceKind::Feed);
    let root = feed.map_or(EXTERNAL, |f| f.id.as_str());

    let mut edges: HashMap<&str, Edge> = HashMap::new();
    let mut earth: HashMap<&str, &Wire> = HashMap::new();
    for w in &nets.wires {
        // A hand wire to a supply line is drawn by the link alone: it is no step of the chain.
        if w.from.device == BUS || w.to.device == BUS {
            continue;
        }
        match w.class {
            WireClass::Power => {
                let edge = edges.entry(w.to.device.as_str()).or_insert_with(|| Edge {
                    parent: w.from.device.as_str(),
                    wires: Vec::new(),
                });
                // A conductor that passes by the switching device (the neutral) comes from the
                // feed: the device still hangs on the switching device, not on the feed.
                if edge.parent == root && w.from.device != root {
                    edge.parent = w.from.device.as_str();
                }
                edge.wires.push(w);
            }
            WireClass::Protective => {
                earth.insert(w.to.device.as_str(), w);
            }
            _ => {}
        }
    }
    // A relay or a contactor fed only on its coil (from a contact) with nothing under it has no
    // power symbol: its wire is drawn to the coil by the general path.
    let coil_only: Vec<&str> = edges
        .iter()
        .filter(|(device, edge)| {
            edge.wires.iter().all(|w| w.to.terminal == "A1")
                && !edges.values().any(|e| e.parent == **device)
        })
        .map(|(device, _)| *device)
        .collect();
    for device in coil_only {
        edges.remove(device);
    }
    // Who feeds whom, in the order of the panel; the chains start at the feed.
    let mut next_of: HashMap<&str, &Device> = HashMap::new();
    let mut starts: Vec<&Device> = Vec::new();
    // Devices on a branch of another device (`from`): chains of their own, hung on that device.
    let mut branches: Vec<&Device> = Vec::new();
    let is_branch = |d: &Device| {
        panel
            .device(&d.from)
            .is_some_and(|s| s.kind != DeviceKind::Feed)
    };
    for d in &panel.devices {
        if let Some(edge) = edges.get(d.id.as_str()) {
            // What hangs on a supply line drops from its bus up in the stack: a chain of its own.
            let on_line = panel
                .device(edge.parent)
                .is_some_and(|p| p.kind == DeviceKind::Line);
            if is_branch(d) || on_line {
                branches.push(d);
            } else if edge.parent == root {
                starts.push(d);
            } else {
                next_of.entry(edge.parent).or_insert(d);
            }
        }
    }
    // A device put by hand on a power sheet gets one even when the generator draws none.
    let hand_placed = layout.placed.iter().any(|(key, at)| {
        matches!(at.sheet, SheetId::Power(_))
            && panel.device(crab_core::split_part(key).0).is_some()
    });
    if starts.is_empty() && branches.is_empty() && !hand_placed {
        return Ok((Vec::new(), Xrefs::new(), Xrefs::new(), TerminalXrefs::new()));
    }
    let mut chains: Vec<Vec<&Device>> = starts
        .iter()
        .map(|&first| chain_from(first, &next_of, panel.devices.len()))
        .collect();
    // With one circuit from the feed, its first protective or switching devices stand across the
    // lines at the entry (a main switch, fuses); the rest of the chain hangs on the buses.
    // A device marked `main` in its properties always stands across the lines at the entry, even
    // when other circuits also hang directly on the feed.
    let mut input: Vec<&Device> = Vec::new();
    if let Some(main) = panel.devices.iter().find(|d| d.main) {
        if let Some(chain) = chains
            .iter_mut()
            .find(|c| c.first().is_some_and(|d| d.id == main.id))
        {
            input.push(chain.remove(0));
        }
    } else if let [only] = chains.as_mut_slice() {
        let count = only
            .iter()
            .take(MAX_INPUT)
            .take_while(|d| {
                // A device with a supply line on its output hangs on the buses: the line goes on
                // from its output by its own rows.
                !panel
                    .devices
                    .iter()
                    .any(|l| l.kind == DeviceKind::Line && l.of == d.id)
            })
            .take_while(|d| {
                // A device on chosen phases (a one-pole breaker on `L2`) hangs on the buses: across
                // the lines its poles stand on the first ones.
                let first_lines = nets.conductors.get(&d.id).is_none_or(|own| {
                    own.iter()
                        .zip(mains(panel.supply))
                        .all(|(name, line)| name == line)
                });
                first_lines
                    && matches!(
                        d.kind,
                        DeviceKind::Breaker
                            | DeviceKind::Rcd
                            | DeviceKind::Fuse
                            | DeviceKind::Switch
                    )
            })
            .count();
        input = only.drain(..count).collect();
    }
    chains.retain(|c| !c.is_empty());
    chains.extend(
        branches
            .iter()
            .map(|&first| chain_from(first, &next_of, panel.devices.len())),
    );

    // Rows: as far apart as the rows of a sheet allow; a longer chain is cut.
    // Each pole of a supply line has a row of its own under the lines of the feed.
    let line_poles: usize = panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Line)
        .filter_map(|d| edges.get(d.id.as_str()))
        .map(|e| e.wires.len().clamp(1, n))
        .sum();
    let feed_h = 80.0 + (n + line_poles) as f32 * BUS_STEP;
    let first_row = page.y0() + feed_h;
    let earth_y = page.y1() - 30.0;
    let room = earth_y - EARTH_ROOM - first_row - HEIGHT;
    let max_rows = (room / MIN_PITCH) as usize + 1;
    let longest = chains.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let rows = longest.min(max_rows);
    let pitch = if rows > 1 {
        (room / (rows - 1) as f32).min(MAX_PITCH)
    } else {
        MAX_PITCH
    };
    let aux_most = panel
        .devices
        .iter()
        .map(|d| match d.kind {
            DeviceKind::Breaker | DeviceKind::Rcd => panel.aux_of(&d.id).count(),
            DeviceKind::Motor => panel.sensors_of(&d.id).count(),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
        .min(4);
    let (x0, col_w, capacity) = if page.format == Format::A4 {
        // On A4 the power columns match the 8 coordinate columns of the sheet frame.
        (page.zone_left(0), page.zone_width(), page.columns())
    } else {
        let col_w = column_width(n, aux_most);
        let capacity = ((page.x1() - page.x0() - 10.0) / col_w) as usize;
        (page.x0() + 5.0, col_w, capacity)
    };
    let grid = Grid {
        page: *page,
        x0,
        col_w,
        first_row,
        pitch,
        entry_y: page.y1() - ENTRY_ROOM,
    };
    // X of the entering line of conductor `k`.
    let line_x = |k: usize| grid.left(0) + contacts_x(0.0) + k as f32 * crate::symbols::POLE;

    // Segments: the first ones of all chains, then the second ones, and so on.
    let mut slot: HashMap<&str, Slot> = HashMap::new();
    for (row, d) in input.iter().enumerate() {
        slot.insert(
            &d.id,
            Slot {
                page: 0,
                col: 0,
                row,
                input: true,
            },
        );
    }
    // The first column of the first sheet is the entry of the lines.
    let first_units = capacity.saturating_sub(1).max(1);
    let mut units = 0;
    for part in 0.. {
        let mut any = false;
        for chain in &chains {
            let Some(segment) = chain.chunks(rows).nth(part) else {
                continue;
            };
            any = true;
            let (page, col) = if page.format == Format::A4 {
                // Zone 1 (col 0) is reserved for the entering lines or incoming transfer, and
                // zone 8 (col 7) for the outgoing transfer, leaving 6 feeder columns in zones 2..=7.
                let per_sheet = capacity.saturating_sub(2).max(1);
                (units / per_sheet, 1 + units % per_sheet)
            } else if units < first_units {
                (0, units + 1)
            } else {
                let rest = units - first_units;
                (1 + rest / capacity, rest % capacity)
            };
            for (row, d) in segment.iter().enumerate() {
                slot.insert(
                    &d.id,
                    Slot {
                        page,
                        col,
                        row,
                        input: false,
                    },
                );
            }
            units += 1;
        }
        if !any {
            break;
        }
    }
    // A line carried on to a sheet the document does not have yet makes the sheets that are
    // missing (empty power sheets with the lines); at most `MAX_EXTRA` of them.
    let placed_sheets = slot.values().map(|s| s.page).max().unwrap_or(0) + 1;
    let wanted = layout
        .bus_to
        .values()
        .map(|to| to.saturating_add(1).saturating_sub(first_sheet))
        .max()
        .unwrap_or(0);
    let total = placed_sheets.max(wanted.min(placed_sheets + MAX_EXTRA));
    // A motor, a load or a power supply gets its earth from the terminal block above it when the
    // block stands in the same column of the same sheet: the earth wire then runs straight up.
    let earth_terminal = |d: &Device| -> Option<&str> {
        if !matches!(
            d.kind,
            DeviceKind::Motor | DeviceKind::Load | DeviceKind::Psu
        ) {
            return None;
        }
        let from = earth.get(d.id.as_str())?.from.device.as_str();
        let (a, b) = (slot.get(from)?, slot.get(d.id.as_str())?);
        let is_terminal = panel
            .device(from)
            .is_some_and(|f| f.kind == DeviceKind::Terminal);
        (is_terminal && a.page == b.page && a.col == b.col).then_some(from)
    };
    let shift_of = |id: &str| layout.shift(&symbol_key("power", id));
    let at = |id: &str| -> Option<Xref> {
        let s = *slot.get(id)?;
        Some(Xref {
            sheet: first_sheet + s.page,
            zone: grid.zone(s, shift_of(id)),
        })
    };
    let places: Xrefs = slot
        .keys()
        .filter_map(|&id| Some((id.to_owned(), at(id)?)))
        .collect();

    // Which sheets have the bus of which conductor: the ones with a drop from the feed.
    let mut has_bus = vec![vec![false; n]; total];
    for (id, s) in &slot {
        if let Some(edge) = edges.get(id) {
            if s.input {
                continue;
            }
            let from_bus = slot.get(edge.parent).is_none_or(|p| p.input);
            for (k, w) in edge.wires.iter().enumerate() {
                // A conductor that passes by the switching device is dropped from its bus too.
                if from_bus || w.from.device == root {
                    let line = line_of(nets, panel.supply, id, k);
                    if let Some(has) = has_bus[s.page].get_mut(line) {
                        *has = true;
                    }
                }
            }
        }
    }
    // The lines of the feed come in on the first sheet and turn into their buses there.
    if let Some(first) = has_bus.first_mut() {
        first.fill(true);
    }

    // Carried on by hand: the lines of a sheet go straight on to the sheet named. The sheets
    // between do not get them; they keep only the lines of their own drops. Ascending order lets
    // a chain (0 to 2, then 2 to 4) pass the lines along. The references follow the sheet named:
    // the end on the source refers to the target, the start on the target refers back to the
    // source, also when a sheet between has a bus of its own.
    let mut carried_to: Vec<Vec<Option<usize>>> = vec![vec![None; n]; total];
    let neutral = mains(panel.supply).iter().position(|m| *m == "N");
    let mut carried_from: Vec<Vec<Option<usize>>> = vec![vec![None; n]; total];
    for index in 0..total {
        for k in 0..n {
            let Some(to) = layout.bus_line_to(index, k) else {
                continue;
            };
            let last = to.saturating_sub(first_sheet).min(total.saturating_sub(1));
            if last > index && has_bus[index][k] {
                carried_to[index][k] = Some(last);
                has_bus[last][k] = true;
                carried_from[last][k] = Some(index);
                // A phase goes with the neutral: N comes along unless that sheet has it already.
                if let Some(nk) = neutral.filter(|&nk| nk != k) {
                    if has_bus[index][nk] && !has_bus[last][nk] && !layout.bus_line_off(index, nk) {
                        has_bus[last][nk] = true;
                        carried_from[last][nk] = Some(index);
                        carried_to[index][nk].get_or_insert(last);
                    }
                }
            }
        }
    }

    // The devices the generator draws, on the power sheets or on the control sheets: a hand
    // placement of them is not drawn again.
    let mut generated = crate::control::generated_on_control(panel, layout, nets);
    generated.extend(slot.keys().map(|id| (*id).to_owned()));
    let mut sheets = Vec::new();
    let mut drawn = TerminalXrefs::new();
    // The coils and auxiliary contacts put on these sheets by hand.
    let mut hand = Xrefs::new();
    for index in 0..total {
        let mut placed: Vec<(&Device, Slot)> = panel
            .devices
            .iter()
            .filter_map(|d| Some((d, *slot.get(d.id.as_str())?)))
            .filter(|(_, s)| s.page == index)
            .collect();
        placed.sort_by_key(|(_, s)| (s.col, s.row));
        let mut c = Canvas::new();
        let mut rails = Rails::new();
        c.use_labels(layout);
        c.set_sheet(&format!("p{index}"));
        // The line can be moved by hand, but not above the frame.
        let bus_raw = |k: usize| {
            (page.y0() + 40.0 + k as f32 * BUS_STEP + layout.shift(&bus_key(index, k)).1)
                .max(page.y0() + 15.0)
        };
        // The neutral stands below every other conductor, wherever the lines are moved to.
        // ...also below the rows of the supply line devices, which are known only later.
        let rows_floor = std::cell::Cell::new(f32::MIN);
        let bus_y = |k: usize| {
            let raw = bus_raw(k);
            let mains = mains(panel.supply);
            if mains.get(k).copied() != Some("N") {
                return raw;
            }
            (0..mains.len())
                .filter(|&o| o != k)
                .map(&bus_raw)
                .fold(raw.max(rows_floor.get() + BUS_STEP), |low, y| {
                    low.max(y + BUS_STEP)
                })
        };

        // The feed: its label and the buses of the conductors.
        match feed {
            Some(f) => {
                c.bold(
                    page.x0() + 2.0,
                    page.y0() + 10.0,
                    &f.designation(),
                    TEXT,
                    Align::Left,
                    INK,
                );
                c.text(
                    page.x0() + 50.0,
                    page.y0() + 10.0,
                    &f.rating,
                    TEXT,
                    Align::Left,
                    WEAK,
                );
            }
            None => c.text(
                page.x0() + 2.0,
                page.y0() + 10.0,
                lang.pick("Питание (внешнее)", "External supply"),
                TEXT,
                Align::Left,
                WEAK,
            ),
        }

        // The kind of the supply, abbreviated as IEC 61293 does (7.1.3.5).
        c.text(
            page.x0() + 400.0,
            page.y0() + 10.0,
            supply_mark(panel.supply, lang),
            TEXT,
            Align::Left,
            INK,
        );

        // The rows of the lines go under the buses above the lines (a bus moved far down by hand
        // does not push them).
        let line_top = placed
            .iter()
            .filter(|(d, _)| d.kind == DeviceKind::Line)
            .map(|(d, s)| grid.place(*s, shift_of(&d.id)).1)
            .fold(f32::MAX, f32::min);
        // The rows stand where the buses stand before any hand move: moving a bus by hand does
        // not move the rows of a supply line (they move by their own key, `rows:`).
        let lines_top = (0..n)
            .filter(|&k| mains(panel.supply).get(k).copied() != Some("N"))
            .map(|k| page.y0() + 40.0 + k as f32 * BUS_STEP)
            .filter(|y| *y < line_top)
            .fold(page.y0() + 40.0 - BUS_STEP, f32::max)
            + BUS_STEP;
        let mut runs = line_runs(&LineSheet {
            panel,
            edges: &edges,
            placed: &placed,
            grid: &grid,
            shift_of: &shift_of,
            first_row: lines_top,
            sheet: first_sheet + index,
            page: index,
            layout,
        });
        // Rows of a supply line carried on by hand: the rows end with a reference to the sheet
        // named, and there they start again with a reference back.
        let target_of = |id: &str| {
            layout
                .line_to(id)
                .map(|to| to.saturating_sub(first_sheet).min(total.saturating_sub(1)))
        };
        let rows_start = page.x0() + 40.0;
        let mut next_row: usize = runs.values().map(|r| r.rows.len()).sum();
        for d in panel.devices.iter().filter(|d| d.kind == DeviceKind::Line) {
            let (Some(sl), Some(to)) = (slot.get(d.id.as_str()), target_of(&d.id)) else {
                continue;
            };
            if sl.input || to <= sl.page {
                continue;
            }
            let poles = poles_of(&edges, &d.id, n);
            if sl.page == index {
                // The start of the carried rows: its zone is the first column of the target sheet.
                if let Some(run) = runs.get_mut(d.id.as_str()) {
                    run.onward = Some(
                        Xref {
                            sheet: first_sheet + to,
                            zone: page.zone(rows_start, lines_top),
                        }
                        .from_sheet(first_sheet + index),
                    );
                }
            } else if to == index {
                let dy = layout.shift(&rows_key(&d.id, index)).1;
                // The rows start at one x, so nothing crosses: the neutral (the last) is the lowest.
                let rows: Vec<f32> = (0..poles)
                    .map(|k| lines_top + (next_row + k) as f32 * BUS_STEP + dy)
                    .collect();
                next_row += poles;
                let names =
                    panel.line_names(d, nets.conductors.get(&d.id).map_or(&[], Vec::as_slice));
                let back = at(&d.id)
                    .map(|x| x.from_sheet(first_sheet + index))
                    .unwrap_or_default();
                let run = LineRun {
                    risers: vec![rows_start; poles],
                    rows,
                    end: page.x1() - crate::bus::TAIL,
                    cut: Some(LineCut {
                        start: rows_start,
                        to_rows: String::new(),
                        to_cut: back,
                    }),
                    onward: None,
                    turn_dy: 0.0,
                };
                c.begin(ItemKind::LineRow {
                    device: d.id.clone(),
                });
                draw_run_rows(&mut c, &vec![0.0; poles], 0.0, &names, &run);
                c.end();
                runs.insert(d.id.as_str(), run);
            }
        }

        // The neutral goes below the lowest row of a supply line.
        if let Some(low) = runs
            .values()
            .flat_map(|r| r.rows.iter().copied())
            .reduce(f32::max)
        {
            rows_floor.set(low);
        }

        // The terminals the generator draws (where a hand wire from another sheet may end).
        let mut pins = Pins::new();
        // Devices.
        let mut geos: HashMap<&str, Geometry> = HashMap::new();
        for &(d, s) in &placed {
            // A contact of a relay is named and referenced by its relay: the coil is the relay's.
            let relay_contact = is_relay_contact(panel, d);
            let coil_at = coils
                .get(if relay_contact {
                    d.of.as_str()
                } else {
                    // The main contacts of another coil go by that coil's references.
                    panel.coil_name(d)
                })
                .map(ToString::to_string);
            let (terminals, nc) = if relay_contact {
                (
                    Some(crate::nets::aux_terminals(panel, d)),
                    changeover_nc(panel, d),
                )
            } else {
                (None, None)
            };
            let aux_at: Vec<AuxNote> = panel
                .aux_of(&d.id)
                .map(|a| {
                    (
                        a.form,
                        coils.get(&a.id).map(ToString::to_string),
                        crate::nets::aux_terminals(panel, a),
                        changeover_nc(panel, a),
                    )
                })
                .collect();
            let sensors: Vec<(String, Option<String>)> = panel
                .sensors_of(&d.id)
                .map(|b| (b.id.clone(), coils.get(&b.id).map(ToString::to_string)))
                .collect();
            // The names of the conductors of a supply line.
            let line_names: Vec<String> = if d.kind == DeviceKind::Line {
                panel.line_names(d, nets.conductors.get(&d.id).map_or(&[], Vec::as_slice))
            } else {
                Vec::new()
            };
            let notes = Notes {
                coil_at: coil_at.as_deref(),
                aux: &aux_at,
                sensors: &sensors,
                sheet: first_sheet + index,
                pe_top: earth_terminal(d).is_some(),
                terminals,
                nc,
                first: panel.terminal_offset(d),
                names: &line_names,
                // The buses of a line end at the right edge of its column.
                bus_to: grid.left(s.col) + grid.col_w - 5.0,
                run: runs.get(d.id.as_str()),
            };
            let pos = grid.place(s, shift_of(&d.id));
            if d.kind == DeviceKind::Module {
                let first_x = panel
                    .element(&d.element)
                    .map(|el| {
                        let boxed = crate::module::box_layout(el);
                        edges
                            .get(d.id.as_str())
                            .and_then(|e| e.wires.first())
                            .and_then(|w| boxed.terminals.iter().find(|t| t.name == w.to.terminal))
                            .map_or(0.0, |t| t.at.0)
                    })
                    .unwrap_or(0.0);
                let box_pos = (contacts_x(pos.0) - first_x, pos.1);
                crate::module::draw_module(&mut c, panel, nets, d, box_pos, &mut pins, false);
                let poles: Vec<f32> = edges
                    .get(d.id.as_str())
                    .map(|e| {
                        e.wires
                            .iter()
                            .enumerate()
                            .map(|(k, w)| {
                                pins.get(&(d.id.clone(), w.to.terminal.clone()))
                                    .map_or(contacts_x(pos.0) + k as f32 * POLE, |(at, _)| at.0)
                            })
                            .collect()
                    })
                    .unwrap_or_else(|| vec![contacts_x(pos.0)]);
                let out_y = panel
                    .element(&d.element)
                    .map_or(pos.1 + HEIGHT, |el| pos.1 + crate::module::box_layout(el).h);
                geos.insert(
                    &d.id,
                    Geometry {
                        poles,
                        in_y: pos.1,
                        out_y,
                        pe: None,
                        pe_top: None,
                    },
                );
                continue;
            }
            let item = c.begin(ItemKind::Symbol {
                view: "power",
                device: d.id.clone(),
                origin: pos,
                ports: Vec::new(),
            });
            // Only the conductors this device gets are drawn as poles.
            let poles = edges
                .get(d.id.as_str())
                .map_or(n, |e| e.wires.len().clamp(1, n));
            let geo = draw_device(&mut c, d, pos, poles, panel.supply, lang, &notes);
            c.end();
            // The rows of a supply line are no part of its symbol: it stays small to click.
            if let Some(run) = runs.get(d.id.as_str()) {
                c.begin(ItemKind::LineRow {
                    device: d.id.clone(),
                });
                draw_run_rows(&mut c, &geo.poles, pos.1, &line_names, run);
                c.end();
            }
            let run = runs.get(d.id.as_str());
            for (k, &x) in geo.poles.iter().enumerate() {
                if let Some(at) = run.and_then(|r| r.load_side(k)) {
                    c.port(item, port(format!("in:{k}"), x, geo.in_y, Dir::Up));
                    c.port(item, port(format!("out:{k}"), at.0, at.1, Dir::Right));
                    continue;
                }
                if s.input {
                    // The lines go up through it: they come in at its lower end.
                    c.port(item, port(format!("in:{k}"), x, geo.out_y, Dir::Down));
                    c.port(item, port(format!("out:{k}"), x, geo.in_y, Dir::Up));
                    continue;
                }
                c.port(item, port(format!("in:{k}"), x, geo.in_y, Dir::Up));
                if geo.out_y != geo.in_y {
                    c.port(item, port(format!("out:{k}"), x, geo.out_y, Dir::Down));
                }
            }
            // The terminals at the same places as the ports: the supply side and the load side of
            // each pole, named as the wires name them (`K1:1`, `Q1:2`).
            for (k, &x) in geo.poles.iter().enumerate() {
                let Some(name) = pole_name(nets, panel.supply, &d.id, k) else {
                    break;
                };
                let (inn, out) = (in_pin(panel, d, k, name), out_pin(panel, d, k, name));
                // An input device stands with the lines going up through it: its supply side is
                // its lower end (`out_y`), where the lines come in, and its load side the top.
                let (in_side, out_side) = if s.input {
                    ((geo.out_y, Dir::Down), (geo.in_y, Dir::Up))
                } else {
                    ((geo.in_y, Dir::Up), (geo.out_y, Dir::Down))
                };
                // A port named as the terminal too (`1`, `2`): a wire drawn by hand starts or ends
                // on it.
                c.port(item, port(inn.terminal.clone(), x, in_side.0, in_side.1));
                if let Some(at) = run.and_then(|r| r.load_side(k)) {
                    c.port(item, port(out.terminal.clone(), at.0, at.1, Dir::Right));
                    pins.insert((inn.device, inn.terminal), ((x, in_side.0), in_side.1));
                    pins.insert((out.device, out.terminal), (at, Dir::Right));
                    continue;
                }
                let mut place = |pin: Pin, (y, dir): (f32, Dir)| {
                    pins.insert((pin.device, pin.terminal), ((x, y), dir));
                };
                place(inn.clone(), in_side);
                if inn != out && (s.input || geo.out_y != geo.in_y) {
                    c.port(item, port(out.terminal.clone(), x, out_side.0, out_side.1));
                    place(out, out_side);
                }
            }
            if let Some((x, y)) = geo.pe {
                c.port(item, port("pe".to_owned(), x, y, Dir::Down));
            }
            if let Some((x, y)) = geo.pe_top {
                let dir = if d.kind == DeviceKind::Terminal {
                    Dir::Down
                } else {
                    Dir::Up
                };
                c.port(item, port("pe".to_owned(), x, y, dir));
            }
            geos.insert(&d.id, geo);
        }

        // Wires: from the buses, between the devices of a segment, and the marks of the cuts.
        let mut bus_end = vec![f32::MIN; n];
        for &(d, s) in &placed {
            let Some(edge) = edges.get(d.id.as_str()) else {
                continue;
            };
            let child = &geos[d.id.as_str()];
            let parent = slot.get(edge.parent).copied();
            if s.input {
                // Across the entering lines: the wire comes from below (the entry or the device
                // under this one) to the lower end of the device.
                let from_y = parent.map_or(grid.entry_y, |_| geos[edge.parent].in_y);
                for (k, w) in edge.wires.iter().enumerate().take(n) {
                    let cx = child.poles[k];
                    c.begin(ItemKind::Wire {
                        key: w.key(),
                        from: End::new(edge.parent, format!("out:{k}")),
                        to: End::new(&d.id, format!("in:{k}")),
                    });
                    c.line(&[(cx, from_y), (cx, child.out_y)], THICK, INK);
                    // The lines of the supply carry no numbers.
                    if w.from.device != root {
                        c.wire_number(
                            &w.label_key(),
                            (cx, (from_y + child.out_y) / 2.0),
                            &w.number.to_string(),
                            INK,
                        );
                    }
                    c.end();
                }
                continue;
            }
            // A device on a branch (`from`) of a device in another column of the sheet: the branch
            // leaves the line under that device at a dot (a junction) and runs to the column.
            let branch = parent
                .filter(|p| is_branch(d) && !p.input && p.page == s.page && p.col != s.col)
                .map(|_| &geos[edge.parent]);
            let from_bus = parent.is_none_or(|p| p.input);
            let joined = parent.is_some_and(|p| !p.input && p.page == s.page && p.col == s.col);
            let up_geo = geos.get(edge.parent);
            // Hangs on a supply line of this sheet: drops from its rows.
            let line_run = parent
                .filter(|p| !p.input)
                .and_then(|_| runs.get(edge.parent));
            let mut from_rows = false;
            for (k, w) in edge.wires.iter().enumerate().take(n) {
                // A wire to the coil of a relay or a contactor (it is fed from a contact) is drawn
                // to the coil, not to the poles: the general path of the hand wires does it.
                if w.to.terminal == "A1" && w.to.device == d.id {
                    continue;
                }
                let cx = child.poles[k];
                // A terminal on the bottom side of a module is reached from below, not by a
                // line through the box.
                let (in_y, from_below) = match (d.kind == DeviceKind::Module)
                    .then(|| pins.get(&(d.id.clone(), w.to.terminal.clone())))
                    .flatten()
                {
                    Some(&(at, Dir::Down)) => (at.1, true),
                    _ => (child.in_y, false),
                };
                let bends = layout.wire_points(&w.key());
                let line = line_of(nets, panel.supply, &d.id, k);
                // The pole of the switching device that takes this conductor.
                let name = pole_name(nets, panel.supply, &d.id, k).unwrap_or_default();
                let up_pole = pole_of(nets, edge.parent, name, k);
                let up_x = up_geo.and_then(|g| g.poles.get(up_pole).copied());
                if let (Some(run), true) = (line_run, w.from.device == edge.parent) {
                    if let Some(y) = run.row_over(up_pole, cx) {
                        c.begin(ItemKind::Wire {
                            key: w.key(),
                            from: End::new(edge.parent, format!("out:{up_pole}")),
                            to: End::new(&d.id, format!("in:{k}")),
                        });
                        let r = route::drop((cx, y), (cx, in_y), 0.0, bends);
                        c.line(&r.points, THICK, INK);
                        c.dot(cx, y, DOT, INK);
                        // A drop from the row of a supply line carries no number, like the lines
                        // of the supply.
                        c.end();
                        crate::control::draw_points(&mut c, &w.key(), bends);
                        from_rows = true;
                        continue;
                    }
                }
                // A conductor that passes by the switching device (the neutral) comes from the
                // bus of its line, like the conductors of a device under the feed.
                let drop =
                    from_bus || w.from.device == root || (up_geo.is_some() && up_x.is_none());
                c.begin(ItemKind::Wire {
                    key: w.key(),
                    // A drop comes from the line of the feed, not from a pole of the device above.
                    from: if drop {
                        End::new(root, format!("out:{line}"))
                    } else {
                        End::new(edge.parent, format!("out:{up_pole}"))
                    },
                    to: End::new(&d.id, format!("in:{k}")),
                });
                if let (Some(up), false, Some(px)) = (branch, drop, up_x) {
                    // Down from the source, along to the column, up its left side, along above
                    // it and down to the device; the dot marks where the line divides.
                    let jy = up.out_y + 12.0 + k as f32 * 4.0;
                    let gx = grid.left(s.col) + 2.0 + k as f32 * 3.0;
                    let yb = in_y - 8.0 - (n - 1 - k) as f32 * 4.0;
                    // Through its points the wire is routed from the source instead.
                    let line = if bends.is_empty() {
                        vec![
                            (px, up.out_y),
                            (px, jy),
                            (gx, jy),
                            (gx, yb),
                            (cx, yb),
                            (cx, in_y),
                        ]
                    } else {
                        route::through(((px, up.out_y), Dir::Down), ((cx, in_y), Dir::Up), bends)
                    };
                    c.line(&line, THICK, INK);
                    c.dot(px, jy, DOT, INK);
                    c.wire_number(
                        &w.label_key(),
                        (gx, (jy + yb) / 2.0),
                        &w.number.to_string(),
                        INK,
                    );
                    c.end();
                    continue;
                }
                let mut label_y = None;
                let mut label_x = cx;
                if drop {
                    // A drop from the bus of the conductor's line. A conductor that passes by the
                    // devices of its column (the neutral past a contactor) goes down right of
                    // their poles and turns to the device just above it, so that it never runs
                    // on a pole of theirs; its number stands with the numbers of the other wires.
                    let y = bus_y(line);
                    let passing = !from_bus && joined;
                    // A wire that comes up to a bottom terminal crosses no device above it.
                    let by_x = if passing && !from_below {
                        placed
                            .iter()
                            .filter(|(o, os)| {
                                os.page == s.page && os.col == s.col && !os.input && o.id != d.id
                            })
                            .filter_map(|(o, _)| geos.get(o.id.as_str()))
                            .filter(|g| g.in_y < in_y)
                            .filter_map(|g| g.poles.last().copied())
                            .fold(cx, |x, last| x.max(last + crate::symbols::POLE))
                    } else {
                        cx
                    };
                    if by_x > cx {
                        let turn = in_y - 8.0;
                        let points = if bends.is_empty() {
                            vec![(by_x, y), (by_x, turn), (cx, turn), (cx, in_y)]
                        } else {
                            route::through(((by_x, y), Dir::Down), ((cx, in_y), Dir::Up), bends)
                        };
                        c.line(&points, THICK, INK);
                    } else {
                        // A drop from the bus: straight, or through the points of the wire.
                        let r = route::drop((cx, y), (cx, in_y), 0.0, bends);
                        c.line(&r.points, THICK, INK);
                    }
                    c.dot(by_x, y, DOT, INK);
                    bus_end[line] = bus_end[line].max(by_x);
                    if passing {
                        label_x = by_x;
                        label_y = Some((geos[edge.parent].out_y + in_y) / 2.0);
                    }
                } else if joined {
                    let up = &geos[edge.parent];
                    let px = up_x.unwrap_or(cx);
                    let r = route::drop(
                        (px, up.out_y),
                        (cx, in_y),
                        route::stagger(k, n, cx - px),
                        bends,
                    );
                    c.line(&r.points, THICK, INK);
                    (label_x, label_y) = (r.label.0, Some(r.label.1));
                } else {
                    // The chain comes from another sheet or column: a stub with the number.
                    c.line(&[(cx, in_y - STUB), (cx, in_y)], THICK, INK);
                }
                // The number runs along the wire, left of it (7.1.3.5).
                let from_y = if drop {
                    bus_y(line)
                } else if joined {
                    geos[edge.parent].out_y
                } else {
                    in_y - STUB
                };
                let label = w.number.to_string();
                if w.from.device != root {
                    c.wire_number(
                        &w.label_key(),
                        (label_x, label_y.unwrap_or((from_y + in_y) / 2.0)),
                        &label,
                        INK,
                    );
                }
                c.end();
                crate::control::draw_points(&mut c, &w.key(), bends);
            }
            if !joined && !from_bus && branch.is_none() && !from_rows {
                if let (Some(from), Some(up)) = (at(edge.parent), panel.device(edge.parent)) {
                    let text = format!(
                        "{} {} {}",
                        lang.pick("от", "from"),
                        up.designation(),
                        from.from_sheet(first_sheet + index)
                    );
                    let centre = (child.poles[0] + child.poles[child.poles.len() - 1]) / 2.0;
                    c.text(
                        centre,
                        child.in_y - STUB - 10.0,
                        &text,
                        TEXT,
                        Align::Center,
                        INK,
                    );
                }
            }
        }
        // The other side of a cut: a stub down from the last device of a segment.
        for &(d, s) in &placed {
            let Some(&next) = next_of.get(d.id.as_str()) else {
                continue;
            };
            let Some(&to) = slot.get(next.id.as_str()) else {
                continue;
            };
            if s.input || (to.page == s.page && to.col == s.col) {
                continue;
            }
            let geo = &geos[d.id.as_str()];
            for (k, w) in edges[next.id.as_str()].wires.iter().enumerate().take(n) {
                // A conductor that passes by from the feed is dropped from its bus on the sheet
                // of the next device, not from this one.
                if w.from.device == root {
                    continue;
                }
                let name = pole_name(nets, panel.supply, &next.id, k).unwrap_or_default();
                let up_pole = pole_of(nets, &d.id, name, k);
                let Some(&x) = geo.poles.get(up_pole) else {
                    continue;
                };
                c.begin(ItemKind::Wire {
                    key: w.key(),
                    from: End::new(&d.id, format!("out:{up_pole}")),
                    to: End::new(&next.id, format!("in:{k}")),
                });
                c.line(&[(x, geo.out_y), (x, geo.out_y + STUB)], THICK, INK);
                let label = w.number.to_string();
                c.wire_number(&w.label_key(), (x, geo.out_y + STUB / 2.0), &label, INK);
                c.end();
            }
            if let Some(at_next) = at(&next.id) {
                let text = format!(
                    "{} {} {}",
                    lang.pick("далее", "next"),
                    next.designation(),
                    at_next.from_sheet(first_sheet + index)
                );
                let centre = (geo.poles[0] + geo.poles[geo.poles.len() - 1]) / 2.0;
                c.text(
                    centre,
                    geo.out_y + STUB + 10.0,
                    &text,
                    TEXT,
                    Align::Center,
                    INK,
                );
            }
        }
        // The lines come in at the lower edge of the first sheet, rise past the devices across
        // them and turn right into their buses.
        // A line a device does not switch (the neutral past a three-pole breaker) passes it: it
        // rises from the last device that has a pole for it, or from the entry.
        // `line` is a bus line: the last device across the lines that takes its conductor.
        let riser_from = |line: usize| {
            let name = mains(panel.supply).get(line).copied().unwrap_or_default();
            input
                .iter()
                .rev()
                .filter_map(|d| Some((d, geos.get(d.id.as_str())?)))
                .find(|(d, g)| match nets.conductors.get(&d.id) {
                    Some(own) => own.iter().any(|c| c == name),
                    None => g.poles.len() > line,
                })
                .map_or(grid.entry_y, |(_, g)| g.in_y)
        };
        // Nothing hangs on the buses (only the devices across the lines are there): the lines stop
        // at the last of them, with no riser and no bus beyond.
        // A main device marked in its properties always lets the lines go on up and right.
        let nothing_hangs = index == 0
            && !input.is_empty()
            && !input.iter().any(|d| d.main)
            && bus_end.iter().all(|e| *e == f32::MIN)
            && has_bus.iter().skip(1).all(|row| row.iter().all(|h| !h));
        for (k, end) in bus_end.iter_mut().enumerate() {
            if index == 0 {
                if !nothing_hangs {
                    *end = end.max(line_x(k) + 40.0);
                }
            } else if *end == f32::MIN && has_bus[index][k] {
                // A line carried over by hand has no drops here: a short run to the frame.
                *end = page.x0() + 140.0;
            }
        }
        // A hand wire from a module or a coil put on this sheet to a supply line: the line goes on to
        // the wire, so that the wire is drawn to it and not as a reference.
        for link in &panel.links {
            for (own, other) in [(&link.from, &link.to), (&link.to, &link.from)] {
                let Some(k) = crab_core::link_bus(other)
                    .and_then(|name| mains(panel.supply).iter().position(|m| *m == name))
                else {
                    continue;
                };
                let Some((id, pin)) = own.split_once(':') else {
                    continue;
                };
                // A module: the place of the terminal in its box. A coil put on this sheet: both
                // its terminals stand at the left edge of its symbol.
                let module = panel
                    .device(id)
                    .filter(|d| d.kind == DeviceKind::Module)
                    .and_then(|d| panel.element(&d.element))
                    .zip(
                        layout
                            .placed
                            .get(id)
                            .filter(|a| a.sheet == SheetId::Power(index)),
                    )
                    .and_then(|(element, at)| {
                        let (dx, _) = layout.shift(&symbol_key("control", id));
                        let boxed = crate::module::box_layout(element);
                        let t = boxed.terminals.iter().find(|t| t.name == pin)?;
                        Some(at.x + dx + t.at.0)
                    });
                let coil_key = crab_core::part_key(id, crab_core::COIL);
                let coil = (pin == "A1" || pin == "A2")
                    .then(|| layout.placed.get(&coil_key))
                    .flatten()
                    .filter(|a| a.sheet == SheetId::Power(index))
                    .map(|at| at.x + layout.shift(&symbol_key("control", &coil_key)).0);
                // A contact put on this sheet: its single pole, both terminals at one x.
                let contact = panel
                    .device(id)
                    .filter(|d| d.kind == DeviceKind::Aux)
                    .and_then(|_| {
                        layout
                            .placed
                            .get(id)
                            .filter(|a| a.sheet == SheetId::Power(index))
                    })
                    .map(|at| contacts_x(at.x + layout.shift(&symbol_key("control", id)).0));
                if let Some(x) = module.or(coil).or(contact) {
                    bus_end[k] = bus_end[k].max(x);
                }
            }
        }
        if index == 0 {
            for k in 0..n {
                // The names hang from one level under the lines: they all start at the same
                // height whatever their length.
                let name = bus_label(panel.supply, k);
                c.vtext(
                    line_x(k),
                    grid.entry_y + 8.0,
                    &name,
                    TEXT,
                    Align::Right,
                    INK,
                );
            }
        }
        for (k, end) in bus_end.iter().enumerate() {
            if *end > f32::MIN {
                let sheet_of = |j: usize| Elsewhere {
                    sheet: first_sheet + j,
                };
                let start = if index == 0 {
                    line_x(k)
                } else {
                    page.x0() + 40.0
                };
                // A line set not to be carried on has no reference to a later sheet, and a sheet
                // after it has none back.
                let prev = carried_from[index][k]
                    .or_else(|| {
                        (0..index)
                            .rev()
                            .find(|&j| has_bus[j][k])
                            .filter(|&j| !layout.bus_line_off(j, k))
                    })
                    .map(sheet_of);
                let next = carried_to[index][k]
                    .or_else(|| {
                        (index + 1..total)
                            .find(|&j| has_bus[j][k])
                            .filter(|_| !layout.bus_line_off(index, k))
                    })
                    .map(sheet_of);
                rails.insert(
                    mains(panel.supply)[k].to_owned(),
                    Rail {
                        y: bus_y(k),
                        from: start,
                        to: bus::stop(page, *end, next.is_some()),
                    },
                );
                c.begin(ItemKind::Bus { index, k });
                bus::draw(
                    &mut c,
                    page,
                    bus_y(k),
                    (start, *end),
                    &bus_label(panel.supply, k),
                    &bus::Style {
                        width: THICK,
                        rgb: INK,
                        bold: false,
                        riser: (index == 0).then(|| riser_from(k)),
                    },
                    prev,
                    next,
                );
                c.end();
            }
        }

        // Protective earth.
        let drops: Vec<(&Device, (f32, f32), &Wire)> = placed
            .iter()
            .filter_map(|(d, _)| {
                let at = geos.get(d.id.as_str())?.pe?;
                Some((*d, at, *earth.get(d.id.as_str())?))
            })
            .collect();
        if !drops.is_empty() {
            // Each earth wire is short and ends with the earth sign.
            for &(d, at, wire) in &drops {
                c.begin(ItemKind::Wire {
                    key: wire.key(),
                    from: End::new(&d.id, "pe"),
                    to: End::new("PE", "earth"),
                });
                draw_earth(&mut c, at, wire.number);
                c.end();
            }
        }

        // The earth of a terminal block: up from its earth terminal to the earth sign.
        for &(d, _) in &placed {
            let (Some(wire), Some((x, y))) = (
                earth.get(d.id.as_str()),
                geos.get(d.id.as_str()).and_then(|g| g.pe_top),
            ) else {
                continue;
            };
            if d.kind != DeviceKind::Terminal {
                continue;
            }
            c.begin(ItemKind::Wire {
                key: wire.key(),
                from: End::new(&d.id, "pe"),
                to: End::new("PE", "earth"),
            });
            draw_earth_up(&mut c, (x, y), wire.number);
            c.end();
        }

        // The earth wires that run up to the terminal block above.
        for &(d, _) in &placed {
            let (Some(term), Some(wire)) = (earth_terminal(d), earth.get(d.id.as_str())) else {
                continue;
            };
            let (Some(from), Some(to)) = (
                geos.get(term).and_then(|g| g.pe_top),
                geos.get(d.id.as_str()).and_then(|g| g.pe_top),
            ) else {
                continue;
            };
            c.begin(ItemKind::Wire {
                key: wire.key(),
                from: End::new(term, "pe"),
                to: End::new(&d.id, "pe"),
            });
            let bends = layout.wire_points(&wire.key());
            let r = route::drop((from.0, from.1 + DOT), (to.0, to.1 - DOT), 0.0, bends);
            c.line(&r.points, THICK, EARTH);
            c.wire_number(&wire.label_key(), r.label, &wire.number.to_string(), EARTH);
            c.end();
            crate::control::draw_points(&mut c, &wire.key(), bends);
        }

        // The captions under the columns that end in a load.
        draw_captions(&mut c, &placed, &geos, &next_of, page);

        // The devices put on the sheet by hand, and the wires drawn by hand between them.
        let view = Hand {
            panel,
            layout,
            nets,
            page,
            refs: Refs {
                power: &places,
                coils,
                terminals,
            },
            rails: &rails,
            lang,
            generated: &generated,
            drawn: general,
        };
        draw_hand(
            &mut c,
            &view,
            SheetId::Power(index),
            total.saturating_sub(1),
            first_sheet + index,
            &mut pins,
            &mut hand,
        );
        note_terminals(&mut drawn, page, first_sheet + index, &pins);

        let title = lang.pick("Силовая часть", "Power circuit");
        let default = if total > 1 {
            format!("{title} ({}/{total})", index + 1)
        } else {
            title.to_owned()
        };
        let id = SheetId::Power(index);
        let caption = layout.caption(id).map_or(default, str::to_owned);
        crate::texts::draw_texts(&mut c, layout, id);
        sheets.push(Sheet::new(Some(id), caption, c));
    }
    Ok((sheets, places, hand, drawn))
}

/// What the rows of the supply lines of a sheet are worked out from.
struct LineSheet<'a, 'b> {
    panel: &'a Panel,
    edges: &'b HashMap<&'a str, Edge<'a>>,
    placed: &'b [(&'a Device, Slot)],
    grid: &'b Grid,
    shift_of: &'b dyn Fn(&str) -> (f32, f32),
    /// Y of the first row under the lines of the feed.
    first_row: f32,
    sheet: usize,
    /// The power sheet (from 0): the keys of the hand moves are made with it.
    page: usize,
    layout: &'b PanelLayout,
}

/// The layout key of the risers of the supply line device `id` on the power sheet `page` (from
/// 0): only its sideways shift is used. Each sheet moves its own.
pub fn run_key(id: &str, page: usize) -> String {
    format!("run:{id}:{page}")
}

/// The layout key of the rows of the supply line device `id` on the power sheet `page`: only its
/// shift up or down is used.
pub fn rows_key(id: &str, page: usize) -> String {
    format!("rows:{id}:{page}")
}

/// The layout key of the turn under the supply line device `id` on the power sheet `page`: only
/// its shift up or down is used.
pub fn turn_key(id: &str, page: usize) -> String {
    format!("turn:{id}:{page}")
}

/// The designation of the feed in the top left corner of a sheet (the power sheets write it with
/// the rating; the other sheets only name it).
pub(crate) fn draw_feed_mark(c: &mut Canvas, panel: &Panel, page: &Page) {
    if let Some(feed) = panel.devices.iter().find(|d| d.kind == DeviceKind::Feed) {
        c.bold(
            page.x0() + 2.0,
            page.y0() + 10.0,
            &feed.designation(),
            TEXT,
            Align::Left,
            INK,
        );
    }
}

/// The poles of a device on the sheet: as many as the conductors it gets.
fn poles_of(edges: &HashMap<&str, Edge>, id: &str, n: usize) -> usize {
    edges.get(id).map_or(n, |e| e.wires.len().clamp(1, n))
}

/// The rows of the supply lines of a sheet (`specs/power-line`, tasks 10–12). The lines take rows
/// in the order of their columns, the first line the upper rows, so a riser never crosses the row
/// of a line to its left. Each line rises right of its device; when a device stands in the way,
/// the line is cut there with a reference and its rows start right of its column.
fn line_runs<'a>(sheet: &LineSheet<'a, '_>) -> HashMap<&'a str, LineRun> {
    let grid = sheet.grid;
    let n = mains(sheet.panel.supply).len();
    // Where the poles of the devices of the sheet stand.
    let boxes: Vec<(&str, f32, f32, f32, f32)> = sheet
        .placed
        .iter()
        .filter(|(d, _)| d.kind != DeviceKind::Line)
        .map(|(d, s)| {
            let (x, y) = grid.place(*s, (sheet.shift_of)(&d.id));
            let first = contacts_x(x);
            let poles = poles_of(sheet.edges, &d.id, n);
            (
                d.id.as_str(),
                first - RUN_STEP,
                first + poles.saturating_sub(1) as f32 * POLE + RUN_STEP,
                y,
                y + HEIGHT,
            )
        })
        .collect();
    let mut runs = HashMap::new();
    let mut row = 0;
    for &(d, s) in sheet.placed {
        if d.kind != DeviceKind::Line || s.input {
            continue;
        }
        let poles = poles_of(sheet.edges, &d.id, n);
        let (left, top) = grid.place(s, (sheet.shift_of)(&d.id));
        // The first pole takes the lowest row and the outermost riser.
        // The rows moved up or down by hand (`rows:<line>`).
        let dy = sheet.layout.shift(&rows_key(&d.id, sheet.page)).1;
        let rows: Vec<f32> = (0..poles)
            .map(|k| sheet.first_row + (row + poles - 1 - k) as f32 * BUS_STEP + dy)
            .collect();
        row += poles;
        // The risers moved sideways by hand (`run:<line>`).
        let outer =
            left + grid.col_w - 2.0 * RUN_STEP + sheet.layout.shift(&run_key(&d.id, sheet.page)).0;
        let risers: Vec<f32> = (0..poles).map(|k| outer - k as f32 * RUN_STEP).collect();
        let lowest = top + poles as f32 * RUN_STEP;
        let upper = rows.iter().copied().fold(f32::MAX, f32::min);
        let taken = boxes.iter().any(|&(id, x0, x1, y0, y1)| {
            id != d.of && risers.iter().any(|&r| r >= x0 && r <= x1) && y1 >= upper && y0 <= lowest
        });
        let at = |x: f32, y: f32| {
            Xref {
                sheet: sheet.sheet,
                zone: grid.page.zone(x, y),
            }
            .from_sheet(sheet.sheet)
        };
        let cut = taken.then(|| {
            let start = left + grid.col_w;
            LineCut {
                start,
                to_rows: at(start, upper),
                to_cut: at(contacts_x(left), top),
            }
        });
        runs.insert(
            d.id.as_str(),
            LineRun {
                rows,
                risers,
                end: grid.page.x1() - crate::bus::TAIL,
                cut,
                onward: None,
                turn_dy: sheet.layout.shift(&turn_key(&d.id, sheet.page)).1,
            },
        );
    }
    runs
}

/// The captions under the columns of a sheet that end in a load (motor, load, power supply): the
/// designation of the load and its rating, centred under the column. A column without a load
/// (a branch ending in a terminal, or a chain cut to the next sheet) has none.
fn draw_captions(
    c: &mut Canvas,
    placed: &[(&Device, Slot)],
    geos: &HashMap<&str, Geometry>,
    next_of: &HashMap<&str, &Device>,
    page: &Page,
) {
    let last = page.y1() - CAPTION_DY;
    for &(d, s) in placed {
        let is_load = matches!(
            d.kind,
            DeviceKind::Motor | DeviceKind::Load | DeviceKind::Psu
        );
        // The load must end its column: the lowest device there, with nothing fed from it.
        let lowest = placed
            .iter()
            .all(|(_, o)| o.input || o.page != s.page || o.col != s.col || o.row <= s.row);
        if s.input || !is_load || !lowest || next_of.contains_key(d.id.as_str()) {
            continue;
        }
        let Some(geo) = geos.get(d.id.as_str()) else {
            continue;
        };
        let (Some(&first), Some(&end)) = (geo.poles.first(), geo.poles.last()) else {
            continue;
        };
        let centre = (first + end) / 2.0;
        let mut lines = caption_lines(&d.designation());
        let rating = d.rating.trim();
        if !rating.is_empty() {
            lines.extend(caption_lines(rating));
        }
        // At most three lines keep the caption clear of the drawing above it.
        if lines.len() > CAPTION_MAX_LINES {
            lines.truncate(CAPTION_MAX_LINES);
            if let Some(tail) = lines.last_mut() {
                tail.push('…');
            }
        }
        c.begin_label(&label_key(&d.id, "column"));
        let n = lines.len();
        for (i, line) in lines.iter().enumerate() {
            let y = last - n.saturating_sub(1).saturating_sub(i) as f32 * CAPTION_LINE_H;
            c.text(centre, y, line, TEXT_S, Align::Center, INK);
        }
        c.end_label();
    }
}

/// The lines of a caption: the text, wrapped at the last space that fits when it is longer than
/// `CAPTION_CHARS`; a second line that is still too long ends with an ellipsis.
fn caption_lines(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= CAPTION_CHARS {
        return vec![text.to_owned()];
    }
    let cut = chars
        .iter()
        .take(CAPTION_CHARS + 1)
        .rposition(|c| *c == ' ')
        .filter(|&i| i > 0)
        .unwrap_or(CAPTION_CHARS);
    let first: String = chars
        .iter()
        .take(cut)
        .collect::<String>()
        .trim_end()
        .to_owned();
    let mut second: String = chars
        .iter()
        .skip(cut)
        .collect::<String>()
        .trim_start()
        .to_owned();
    if second.chars().count() > CAPTION_CHARS {
        second = second.chars().take(CAPTION_CHARS - 1).collect::<String>() + "…";
    }
    vec![first, second]
}

/// The chain that starts with `first`: each device feeds the next one.
fn chain_from<'a>(
    first: &'a Device,
    next_of: &HashMap<&str, &'a Device>,
    limit: usize,
) -> Vec<&'a Device> {
    let mut chain = vec![first];
    while let Some(&next) = next_of.get(chain[chain.len() - 1].id.as_str()) {
        // A feeding loop would never end: stop at a device seen before.
        if chain.len() > limit {
            break;
        }
        chain.push(next);
    }
    chain
}

fn port(name: String, x: f32, y: f32, dir: Dir) -> Port {
    Port { name, x, y, dir }
}
