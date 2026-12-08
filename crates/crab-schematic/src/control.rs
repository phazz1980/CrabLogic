//! The control sheets: a ladder between two rails, the `+24V` rail at the top and the `0V` rail at
//! the bottom, as in the EPLAN sample (`specs/panel-free-sheets`).
//!
//! Every used terminal of the board is a channel box of the board (`-A1:IO5`) that stands where
//! its circuit uses it: an output above its coil, an input under its contact or button and above
//! the `0V` rail. One column per terminal; the columns of one load are next to each other, and a
//! column name (the tag) stands under the rails. The contact table of a coil stands under the
//! `0V` rail, under its coil.
//!
//! A sheet holds 13 columns at most; a group of columns that does not fit into the rest of a sheet
//! starts the next one.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crab_core::panel_layout::label_key;
use crab_core::{
    link_bus, part_key, split_part, symbol_key, ContactForm, Device, DeviceKind, Panel,
    PanelLayout, Project, SheetId, COIL, MAX_SHEETS,
};

use crate::bus::{self, Elsewhere, TAIL};
use crate::canvas::{Align, Canvas, DOT, EARTH, INK, LOW, TEXT, TEXT_S, THICK, THIN, WEAK};
use crate::doc::{Page, Sheet};
use crate::hit::Bounds;
use crate::lang::Lang;
use crate::nets::{
    aux_terminals, changeover_nc, mains, terminals_of, Nets, Pin, Wire, WireClass, BOARD, BUS,
    EXTERNAL, LINE_IN,
};
use crate::route;
use crate::scene::{Dir, End, ItemKind, Port};
use crate::symbols::{
    contacts_x, draw_aux_field, draw_channel, draw_device, draw_field_device, draw_table, Field,
    Notes, AUX_H, CHANNEL_H, FIELD_PITCH, POLE, SENSOR_SIGNAL_DX,
};
use crate::xref::{TerminalXrefs, Xref, Xrefs};

/// Distance between the columns: the room of the widest device of a column.
const PITCH: f32 = FIELD_PITCH;
/// The columns start this far right of the left edge of the body.
const COLUMN_DX: f32 = 60.0;
/// Room kept right of the last column, before the right edge of the body.
const COLUMN_RIGHT_ROOM: f32 = 10.0;
/// The `+24V` rail stands this far below the top of the body.
const PLUS_RAIL_DY: f32 = 60.0;
/// The rails start this far right of the left edge of the body (room for the reference of the
/// previous sheet).
const RAIL_DX: f32 = 50.0;
/// The `0V` rail stands this far above the bottom of the body: room under it for the contact
/// tables and for the captions of the columns.
const ZERO_RAIL_DY: f32 = 180.0;
/// The top of an output channel stands this far under the `+24V` rail; it is not joined to it.
const OUT_CHANNEL_DY: f32 = 30.0;
/// The top of an input channel stands this far above the `0V` rail; it is not joined to it.
const IN_CHANNEL_DY: f32 = 50.0;
/// A contact or a button on an input stands this far under the `+24V` rail.
const INPUT_DY: f32 = 40.0;
/// Height of a coil, from its `A1` to its `A2` terminal.
const COIL_H: f32 = 50.0;
/// The `A2` terminal of a coil stands this far above the `0V` rail.
const COIL_FOOT: f32 = 20.0;
/// The contact table under a coil starts this far under the `0V` rail.
const TABLE_DY: f32 = 16.0;
/// Name of the part that is the contact table of a coil (`K1/table`).
const TABLE: &str = "table";
/// The table of a coil reaches this far left of the coil: the references of its rows (`/12.3`)
/// stand left of the contacts.
const TABLE_LEFT_ROOM: f32 = 84.0;
/// Distance between the contacts that stand in series with a coil, above it (at most; fewer
/// contacts take less room, more of them are packed closer, see `series_step`).
const SERIES_STEP: f32 = 80.0;
/// A contact in series keeps this far from the channel above it and from the coil below it.
const SERIES_MARGIN: f32 = 10.0;
/// Half the height of a device of the control sheet (a sensor, a contact, a coil): its reference
/// stands at its middle.
const HALF_FIELD_H: f32 = 25.0;
/// The most rows of a contact table under a coil; the last line is `+N` when there are more (the
/// rows shown are one less).
const MAX_TABLE_LINES: usize = 8;
/// The note under the `0V` rail stands this far under the rail, its lines this far apart.
const NOTE_DY: f32 = 18.0;
/// Room kept between the note under the `0V` rail and the table of the first column.
const NOTE_GAP: f32 = 12.0;
/// Width of a character of the note, about half its size (for the room it takes).
const NOTE_CHAR_W: f32 = 0.5 * TEXT_S;
/// The last line of a column caption stands this far above the bottom of the body.
const CAPTION_DY: f32 = 30.0;
/// Pitch of the lines of a column caption and of the note under the `0V` rail.
const CAPTION_LINE_H: f32 = 14.0;
/// Longest tag on one line of a column caption; a longer one is wrapped to two lines.
const CAPTION_CHARS: usize = 14;
/// A load is looked for at most this many devices along the `load` links.
const LOAD_STEPS: usize = 10;
/// The note under the `0V` rail stands this far right of the left edge of the body.
const NOTE_DX: f32 = 12.0;

/// The wire that ends at the terminal `terminal` of `device`.
fn find_wire<'a>(nets: &'a Nets, device: &str, terminal: &str) -> Option<&'a Wire> {
    nets.wires.iter().find(|w| {
        !nets.manual.contains(&w.key())
            && ((w.from.device == device && w.from.terminal == terminal)
                || (w.to.device == device && w.to.terminal == terminal))
    })
}

fn port(name: &str, (x, y): (f32, f32), dir: Dir) -> Port {
    Port {
        name: name.to_owned(),
        x,
        y,
        dir,
    }
}

/// Terminals of a device that go to the buses: the `+24V` one and the `0V` one.
fn bus_terminals(panel: &Panel, device: &Device) -> (String, String) {
    let (plus, minus) = match device.kind {
        DeviceKind::Contactor | DeviceKind::Relay => (String::new(), "A2".to_owned()),
        DeviceKind::Sensor => ("+".to_owned(), "-".to_owned()),
        // The contact on an input is fed through its first terminal, like a button.
        DeviceKind::Aux => (aux_terminals(panel, device).0, String::new()),
        _ => ("1".to_owned(), String::new()),
    };
    (plus, minus)
}

/// The terminal of `device` that a port of its symbol on the control sheet stands for (the ports
/// of the devices of the columns are named by place, those of the board and of the devices put on
/// the sheet by hand by terminal).
pub fn terminal_of_port(panel: &Panel, device: &Device, port: &str) -> String {
    let (near, far) = aux_terminals(panel, device);
    match (device.kind, port) {
        (DeviceKind::Contactor | DeviceKind::Relay, "signal") => "A1".to_owned(),
        (DeviceKind::Contactor | DeviceKind::Relay, "minus") => "A2".to_owned(),
        (DeviceKind::Sensor, "signal") => "S".to_owned(),
        (DeviceKind::Sensor, "plus") => "+".to_owned(),
        (DeviceKind::Sensor, "minus") => "-".to_owned(),
        (DeviceKind::Button, "signal") => "2".to_owned(),
        (DeviceKind::Button, "plus") => "1".to_owned(),
        (DeviceKind::Aux, "signal" | "down") => far,
        (DeviceKind::Aux, "plus" | "up") => near,
        _ => port.to_owned(),
    }
}

/// Where the terminals of the sheet are: the place and the direction a wire leaves in.
pub(crate) type Pins = HashMap<(String, String), ((f32, f32), Dir)>;

/// Draws a device put on the sheet by hand: a box with the designation and its terminals along
/// the top and the bottom edge, except the terminals in `leave_out` (drawn elsewhere, such as the
/// coil terminals of a contactor put on the sheet as its own coil symbol). Returns nothing; the
/// terminals are noted in `pins`.
pub(crate) fn draw_manual(
    c: &mut Canvas,
    panel: &Panel,
    device: &Device,
    (x, y): (f32, f32),
    leave_out: &[&str],
    pins: &mut Pins,
) {
    let terminals: Vec<String> = terminals_of(panel, device)
        .into_iter()
        .filter(|t| !leave_out.contains(&t.as_str()))
        .collect();
    let top_n = terminals.len().div_ceil(2);
    let bottom_n = terminals.len() - top_n;
    let (w, h) = (top_n.max(2) as f32 * 20.0 + 10.0, 40.0);
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (x, y),
        ports: Vec::new(),
    });
    c.rect(x, y, w, h, THIN, INK);
    c.bold(
        x + w / 2.0,
        y + h / 2.0 + 5.0,
        &device.designation(),
        TEXT,
        Align::Center,
        INK,
    );
    if !device.rating.is_empty() {
        c.text(
            x + w / 2.0,
            y + h + 14.0,
            &device.rating,
            TEXT_S,
            Align::Center,
            WEAK,
        );
    }
    c.end();
    for (i, terminal) in terminals.iter().enumerate() {
        let (row, k, count) = if i < top_n {
            (0, i, top_n)
        } else {
            (1, i - top_n, bottom_n)
        };
        let step = w / count as f32;
        let px = x + step * (k as f32 + 0.5);
        let (py, dir, ty) = if row == 0 {
            (y, Dir::Up, y - 6.0)
        } else {
            (y + h, Dir::Down, y + h + 12.0)
        };
        c.circle(px, py, DOT, THIN, INK);
        c.text(px, ty, terminal, TEXT_S, Align::Center, INK);
        c.port(item, port(terminal, (px, py), dir));
        pins.insert((device.id.clone(), terminal.clone()), ((px, py), dir));
    }
}

/// The places of the devices on the other sheets, which the symbols drawn on a sheet write under
/// their devices (the contacts under a coil, the references of the hand-placed parts).
#[derive(Clone, Copy)]
pub(crate) struct Refs<'a> {
    /// Where the devices stand on the power sheets.
    pub power: &'a Xrefs,
    /// Where the coils and the auxiliary contacts are drawn.
    pub coils: &'a Xrefs,
    /// Where every terminal drawn on the sheets is (the other ends of the hand wires).
    pub terminals: &'a TerminalXrefs,
}

/// A bus line drawn on a sheet, for a hand wire to join: its height and the span it runs over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rail {
    pub y: f32,
    pub from: f32,
    pub to: f32,
}

/// The bus lines drawn on a sheet, by the name a link end gives them (`+24V`, `L1`).
pub(crate) type Rails = HashMap<String, Rail>;

/// Notes where the terminals of the sheet `sheet` are drawn, for the hand wires that end on another
/// sheet. The first sheet that has a terminal keeps its place.
pub(crate) fn note_terminals(into: &mut TerminalXrefs, page: &Page, sheet: usize, pins: &Pins) {
    for (key, (at, _)) in pins {
        into.entry(key.clone()).or_insert_with(|| Xref {
            sheet,
            zone: page.zone(at.0, at.1),
        });
    }
}

/// The keys of the devices and of their parts that the generator draws on the control sheets: the
/// devices bound to a terminal of the board (with the coil of a contactor or relay, `K1/coil`),
/// and the auxiliary contacts in series with a coil. A hand placement of them is not drawn again:
/// the generator wins. The exception is an input device (a sensor, a button, a contact) put by
/// hand: the hand placement is its symbol, the ladder keeps only the channel of its terminal.
pub(crate) fn generated_on_control(
    panel: &Panel,
    layout: &PanelLayout,
    nets: &Nets,
) -> HashSet<String> {
    let mut set = HashSet::new();
    for terminal in &nets.board_terminals {
        let Some(device) = panel.device(&terminal.device) else {
            continue;
        };
        let coil_device = panel.has_own_coil(device);
        if coil_device || !layout.placed.contains_key(&device.id) {
            set.insert(device.id.clone());
        }
        if coil_device
            && !layout.placed.contains_key(&part_key(&device.id, COIL))
            && !panel.links.iter().any(|link| {
                [link.from.as_str(), link.to.as_str()]
                    .into_iter()
                    .any(|end| {
                        end == format!("{}:A1", device.id) || end == format!("{}:A2", device.id)
                    })
            })
        {
            set.insert(part_key(&device.id, COIL));
        }
    }
    set.extend(
        panel
            .devices
            .iter()
            .filter(|d| d.kind == DeviceKind::Aux && !d.series.is_empty())
            .map(|d| d.id.clone()),
    );
    set
}

/// Keys of the wires that the generator (and the hand wires) draw on some sheet. The automatic
/// wires that no sheet draws are drawn the general way, like hand wires (`draw_links`).
pub(crate) type DrawnWires = HashSet<String>;

/// The keys of the wires drawn on the sheets.
pub(crate) fn drawn_wires<'a>(sheets: impl IntoIterator<Item = &'a Sheet>) -> DrawnWires {
    sheets
        .into_iter()
        .flat_map(|sheet| &sheet.items)
        .filter_map(|item| match &item.kind {
            ItemKind::Wire { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect()
}

/// What the hand-placed items of the drawing sheets are drawn with.
pub(crate) struct Hand<'a> {
    pub panel: &'a Panel,
    pub layout: &'a PanelLayout,
    pub nets: &'a Nets,
    pub page: &'a Page,
    pub refs: Refs<'a>,
    /// The bus lines this sheet draws.
    pub rails: &'a Rails,
    /// Language of the texts of the symbols.
    pub lang: Lang,
    /// Keys (`K1`, `K1/coil`) of the devices and parts the generator draws on some sheet: a hand
    /// placement under such a key is not drawn.
    pub generated: &'a HashSet<String>,
    /// The wires the generator draws on some sheet. `None` while the sheets are only collected
    /// for these keys: then the automatic wires are not drawn yet.
    pub drawn: Option<&'a DrawnWires>,
}

/// Whether the item put on the sheet `at` is drawn on the sheet `on`: its own sheet, or, for a
/// sheet past the last one of its kind (`last` is the number of the last sheet of the kind the
/// generator makes), the last sheet of that kind. A free sheet past the cap (`MAX_SHEETS`) lands on the last one.
fn drawn_on(at: SheetId, on: SheetId, last: usize) -> bool {
    match (at, on) {
        (SheetId::Power(k), SheetId::Power(n))
        | (SheetId::Control(k), SheetId::Control(n))
        | (SheetId::Free(k), SheetId::Free(n)) => k == n || (n == last && k > last),
        _ => false,
    }
}

/// Control sheets that the hand placements need when the generator draws none: up to the last
/// `Control(j)` that a device not drawn elsewhere is put on.
fn hand_control_count(project: &Project, generated: &HashSet<String>) -> usize {
    project
        .panel_layout
        .placed
        .iter()
        .filter(|(key, _)| {
            project.panel.device(split_part(key).0).is_some() && !generated.contains(*key)
        })
        .filter_map(|(_, at)| match at.sheet {
            SheetId::Control(j) => Some(j.saturating_add(1)),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .min(MAX_SHEETS)
}

/// Draws what is put by hand on the sheet `on` (see `drawn_on`; `last` is the number of the last
/// sheet of its kind): the devices and the coil parts, then the wires drawn by hand between the
/// terminals of the sheet. `sheet` is the document number of the sheet. `pins` holds the
/// terminals drawn on the sheet so far (the generator's ones too, where it draws them); the
/// coils and auxiliary contacts put here are added to `found` under the names the other sheets
/// refer to them by.
pub(crate) fn draw_hand(
    c: &mut Canvas,
    hand: &Hand,
    on: SheetId,
    last: usize,
    sheet: usize,
    pins: &mut Pins,
    found: &mut Xrefs,
) {
    let (panel, layout, page) = (hand.panel, hand.layout, hand.page);
    for (key, at) in &layout.placed {
        let (id, _) = split_part(key);
        if panel.device(id).is_none()
            || !drawn_on(at.sheet, on, last)
            || hand.generated.contains(key)
        {
            continue;
        }
        let (dx, dy) = layout.shift(&symbol_key("control", key));
        // A coordinate from the file may be far off the page (or not a number).
        let near = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo };
        let origin = (
            near(at.x + dx, page.x0() - 100.0, page.x1() + 100.0),
            near(at.y + dy, page.y0() - 100.0, page.y1() + 100.0),
        );
        draw_placed(c, hand, key, origin, sheet, pins);
        if let Some((name, xref)) = placed_xref(panel, key, origin, page, sheet) {
            found.insert(name, xref);
        }
    }
    draw_links(c, hand, sheet, pins);
}

/// Length of the stub a hand wire leaves its terminal with, up to the break mark, when its other
/// end is on another sheet or on a supply line this sheet does not draw.
const BREAK_STUB: f32 = 14.0;
/// The table under a coil put by hand starts this far under the break of its `A2` wire.
const HAND_TABLE_GAP: f32 = 24.0;

/// The thickness of a hand wire: as the other wires of its sheet, thick on a power sheet (the one
/// with supply lines), thin elsewhere.
fn link_width(hand: &Hand) -> f32 {
    if hand.rails.is_empty() {
        THIN
    } else {
        THICK
    }
}

/// Draws the wires drawn by hand between terminals (`panel.links`), each with its number, on the
/// sheet `sheet`. A wire with both ends in `pins` is drawn to its end. A wire with one end here
/// (`pins`) is drawn to a break mark: a supply line this sheet draws is reached by a vertical wire,
/// any other ends in a stub that is named with the place of the other end (`/2.3`) or with the name
/// of the line. A link the nets do not know (an unknown line) is not drawn.
pub(crate) fn draw_links(c: &mut Canvas, hand: &Hand, sheet: usize, pins: &Pins) {
    let symbols = c.symbol_bounds();
    let lanes = bundle_lanes(hand.panel.links.iter().filter_map(|l| {
        let at = |end: &str| {
            let (device, terminal) = end.split_once(':')?;
            pins.get(&(device.to_owned(), terminal.to_owned())).copied()
        };
        Some((l.key(), at(&l.from)?, at(&l.to)?))
    }));
    for link in &hand.panel.links {
        let Some(wire) = hand.nets.wires.iter().find(|w| w.key() == link.key()) else {
            continue;
        };
        let at = |end: &str| {
            let (device, terminal) = end.split_once(':')?;
            pins.get(&(device.to_owned(), terminal.to_owned())).copied()
        };
        let (from_device, from_terminal) = link.from.split_once(':').unwrap_or((&link.from, ""));
        let (to_device, to_terminal) = link.to.split_once(':').unwrap_or((&link.to, ""));
        let kind = || ItemKind::Wire {
            key: link.key(),
            from: End::new(from_device, from_terminal),
            to: End::new(to_device, to_terminal),
        };
        match (at(&link.from), at(&link.to)) {
            (Some(a), Some(b)) if hand.layout.is_broken(&link.key()) => {
                draw_stub(c, hand, sheet, (wire, kind()), a, &link.to, true);
                draw_stub(c, hand, sheet, (wire, kind()), b, &link.from, true);
            }
            (Some(a), Some(b)) => {
                c.begin(kind());
                let width = link_width(hand);
                let lane = lanes.get(&link.key()).copied().unwrap_or(0.0);
                let bends = hand.layout.wire_points(&link.key());
                let points = link_route(a, b, lane, bends, &symbols);
                c.line(&points, width, INK);
                c.dot(a.0 .0, a.0 .1, DOT, INK);
                c.dot(b.0 .0, b.0 .1, DOT, INK);
                if !is_supply_wire(hand.panel, wire) {
                    let mid = route::label_at(&points);
                    c.wire_number(&wire.label_key(), mid, &wire.number.to_string(), INK);
                }
                c.end();
                draw_points(c, &link.key(), bends);
            }
            // A wire to a supply line goes to the line unless it was turned into a reference.
            (Some(near), None) => {
                let broken = hand.layout.is_broken(&link.key());
                draw_stub(c, hand, sheet, (wire, kind()), near, &link.to, broken)
            }
            (None, Some(near)) => {
                let broken = hand.layout.is_broken(&link.key());
                draw_stub(c, hand, sheet, (wire, kind()), near, &link.from, broken)
            }
            (None, None) => {}
        }
    }
    if let Some(drawn) = hand.drawn {
        draw_general(c, hand, sheet, drawn, pins);
    }
}

/// Whether a wire is a supply line: it starts at the feed or at a supply line. Such wires carry
/// no number on the sheets.
fn is_supply_wire(panel: &Panel, wire: &Wire) -> bool {
    wire.from.device == EXTERNAL
        || wire.from.device == BUS
        || panel
            .device(&wire.from.device)
            .is_some_and(|d| d.kind == DeviceKind::Feed)
}

/// The end of an automatic wire as a link end names it: a supply line (`bus:0V`, also the `0V` and
/// `+24V` terminals of a source), or the terminal (`K1:A2`).
fn general_end(pin: &Pin) -> String {
    let supply = matches!(pin.terminal.as_str(), "+24V" | "0V");
    if pin.device == BUS || pin.device == EXTERNAL || (pin.device != BOARD && supply) {
        format!("{BUS}:{}", pin.terminal)
    } else {
        pin.to_string()
    }
}

/// Draws the automatic wires that no sheet draws (`drawn` does not hold them) and that have an end
/// on this sheet, the way the hand wires are drawn: between two terminals of the sheet with a
/// route, from one terminal to a break mark otherwise. A hand wire is not one of them.
fn draw_general(c: &mut Canvas, hand: &Hand, sheet: usize, drawn: &DrawnWires, pins: &Pins) {
    let symbols = c.symbol_bounds();
    let lanes = bundle_lanes(hand.nets.wires.iter().filter_map(|w| {
        let key = w.key();
        if hand.nets.manual.contains(&key) || drawn.contains(&key) {
            return None;
        }
        let here = |pin: &Pin| {
            pins.get(&(pin.device.clone(), pin.terminal.clone()))
                .copied()
        };
        Some((key, here(&w.from)?, here(&w.to)?))
    }));
    for wire in &hand.nets.wires {
        let key = wire.key();
        if hand.nets.manual.contains(&key) || drawn.contains(&key) {
            continue;
        }
        let here = |pin: &Pin| {
            pins.get(&(pin.device.clone(), pin.terminal.clone()))
                .copied()
        };
        let kind = || ItemKind::Wire {
            key: key.clone(),
            from: End::new(&wire.from.device, &wire.from.terminal),
            to: End::new(&wire.to.device, &wire.to.terminal),
        };
        match (here(&wire.from), here(&wire.to)) {
            (Some(a), Some(b)) if hand.layout.is_broken(&key) => {
                draw_stub(
                    c,
                    hand,
                    sheet,
                    (wire, kind()),
                    a,
                    &general_end(&wire.to),
                    true,
                );
                draw_stub(
                    c,
                    hand,
                    sheet,
                    (wire, kind()),
                    b,
                    &general_end(&wire.from),
                    true,
                );
            }
            (Some(a), Some(b)) => {
                c.begin(kind());
                let lane = lanes.get(&key).copied().unwrap_or(0.0);
                let bends = hand.layout.wire_points(&key);
                let points = link_route(a, b, lane, bends, &symbols);
                c.line(&points, THIN, INK);
                c.dot(a.0 .0, a.0 .1, DOT, INK);
                c.dot(b.0 .0, b.0 .1, DOT, INK);
                if !is_supply_wire(hand.panel, wire) {
                    let mid = route::label_at(&points);
                    c.wire_number(&wire.label_key(), mid, &wire.number.to_string(), INK);
                }
                c.end();
                draw_points(c, &key, bends);
            }
            (Some(near), None) => {
                draw_stub(
                    c,
                    hand,
                    sheet,
                    (wire, kind()),
                    near,
                    &general_end(&wire.to),
                    false,
                );
            }
            (None, Some(near)) => {
                draw_stub(
                    c,
                    hand,
                    sheet,
                    (wire, kind()),
                    near,
                    &general_end(&wire.from),
                    false,
                );
            }
            (None, None) => {}
        }
    }
}

/// Draws the part of a hand wire on this sheet, from its terminal `near` (its place and the
/// direction it leaves in) to the end `far`, which is not on this sheet.
fn draw_stub(
    c: &mut Canvas,
    hand: &Hand,
    sheet: usize,
    (wire, kind): (&Wire, ItemKind),
    (point, dir): ((f32, f32), Dir),
    far: &str,
    named: bool,
) {
    if let Some(rail) = link_bus(far)
        .filter(|_| !named)
        .and_then(|name| hand.rails.get(name))
    {
        if (rail.from..=rail.to).contains(&point.0) {
            c.begin(kind);
            // Straight down to the line: a wire to a supply line has no bends.
            let end = (point.0, rail.y);
            c.line(&[point, end], link_width(hand), INK);
            c.dot(point.0, point.1, DOT, INK);
            c.dot(end.0, end.1, DOT, INK);
            if !is_supply_wire(hand.panel, wire) {
                let mid = (point.0, (point.1 + rail.y) / 2.0);
                c.wire_number(&wire.label_key(), mid, &wire.number.to_string(), INK);
            }
            c.end();
            return;
        }
    }
    let (dx, dy) = match dir {
        Dir::Up => (0.0, -1.0),
        Dir::Down => (0.0, 1.0),
        Dir::Left => (-1.0, 0.0),
        Dir::Right => (1.0, 0.0),
    };
    let tip = (point.0 + dx * BREAK_STUB, point.1 + dy * BREAK_STUB);
    // The name of the line, or the place of the other end when it is drawn on another sheet.
    let label = match link_bus(far) {
        Some(name) => Some(name.to_owned()),
        None => far
            .split_once(':')
            .and_then(|(device, terminal)| {
                hand.refs
                    .terminals
                    .get(&(device.to_owned(), terminal.to_owned()))
            })
            .filter(|at| named || at.sheet != sheet)
            .map(|at| at.to_string()),
    }
    // A wire turned into a break names the other end when no sheet reference tells where it is.
    .or_else(|| named.then(|| far.to_owned()));
    c.begin(kind);
    c.line(&[point, tip], link_width(hand), INK);
    c.dot(point.0, point.1, DOT, INK);
    // The break mark: an arrow head at the end of the stub, pointing on to the other end.
    let back = (tip.0 - dx * 6.0, tip.1 - dy * 6.0);
    let (wx, wy) = (-dy * 3.0, dx * 3.0);
    c.line(
        &[(back.0 + wx, back.1 + wy), tip, (back.0 - wx, back.1 - wy)],
        THIN,
        INK,
    );
    if let Some(text) = label {
        let (x, align) = if dx < 0.0 {
            (tip.0 - 5.0, Align::Right)
        } else {
            (tip.0 + 5.0, Align::Left)
        };
        // The reference is small: the stubs of neighbouring poles stand close together.
        c.text(x, tip.1 + 4.0, &text, TEXT_S, align, INK);
    }
    let mid = ((point.0 + tip.0) / 2.0, (point.1 + tip.1) / 2.0);
    if !is_supply_wire(hand.panel, wire) {
        c.wire_number(&wire.label_key(), mid, &wire.number.to_string(), INK);
    }
    c.end();
}

/// One contact of the table under a coil: its two terminals, its form, and the reference of the
/// sheet where it is drawn (`/2.2`), if it is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContactRow {
    pub near: String,
    pub far: String,
    pub form: ContactForm,
    /// For a changeover contact: its normally closed terminal (`12`, with `near` `11` and `far`
    /// `14`). `None` for the other forms.
    pub changeover: Option<String>,
    pub at: Option<String>,
}

impl ContactRow {
    /// Lines of the table the row takes: a changeover contact takes two.
    pub(crate) fn lines(&self) -> usize {
        if self.changeover.is_some() {
            2
        } else {
            1
        }
    }
}

/// The table of the contacts under a coil: the rows, and how many contacts are not shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ContactTable {
    pub rows: Vec<ContactRow>,
    pub hidden: usize,
}

/// The table of the contacts under the coil of `device`, one row per contact, in the order of the
/// panel: the main contacts, one row per pole (`1`-`2`, `3`-`4`), where the device stands on the
/// power sheets, then every auxiliary contact with its terminals (`13`-`14`, `21`-`22` closed),
/// where it is drawn. A reference is left out where the contact is not drawn. Empty for a device
/// without a coil.
pub(crate) fn contact_table(
    panel: &Panel,
    device: &Device,
    power: &Xrefs,
    coils: &Xrefs,
    nets: &Nets,
) -> ContactTable {
    if !panel.has_own_coil(device) {
        return ContactTable::default();
    }
    // A relay has no main contacts of its own (only old projects keep them): the table lists
    // the contacts bound to the coil.
    let own_poles = device.kind != DeviceKind::Relay || device.poles.is_some();
    let poles: Vec<String> = terminals_of(panel, device)
        .into_iter()
        .filter(|t| t != "A1" && t != "A2" && own_poles)
        .collect();
    // The rows follow the conductors the device really gets (as the wires do), not its default poles.
    let poles: Vec<String> = match nets.conductors.get(&device.id).filter(|c| !c.is_empty()) {
        Some(c) => poles.into_iter().take(2 * c.len()).collect(),
        None => poles,
    };
    let pole_at = power.get(&device.id).map(|at| at.to_string());
    let mut rows: Vec<ContactRow> = poles
        .chunks(2)
        .filter_map(|pair| match pair {
            [near, far] => Some(ContactRow {
                near: near.clone(),
                far: far.clone(),
                form: ContactForm::No,
                changeover: None,
                at: pole_at.clone(),
            }),
            _ => None,
        })
        .collect();
    // The main contacts that stand on this coil (contactors with `of`), pole by pole.
    for contacts in panel.power_contacts_of(&device.id) {
        let at = power.get(&contacts.id).map(|at| at.to_string());
        let own: Vec<String> = terminals_of(panel, contacts)
            .into_iter()
            .filter(|t| t != "A1" && t != "A2")
            .collect();
        for pair in own.chunks(2) {
            if let [near, far] = pair {
                rows.push(ContactRow {
                    near: near.clone(),
                    far: far.clone(),
                    form: ContactForm::No,
                    changeover: None,
                    at: at.clone(),
                });
            }
        }
    }
    for aux in panel.aux_of(&device.id) {
        let (near, far) = aux_terminals(panel, aux);
        rows.push(ContactRow {
            near,
            far,
            form: aux.form,
            changeover: changeover_nc(panel, aux),
            // A contact of a relay with a load is drawn on the power sheet, not beside its coil.
            at: coils
                .get(&aux.id)
                .or_else(|| power.get(&aux.id))
                .map(|at| at.to_string()),
        });
    }
    limit_table(rows)
}

/// Keeps the table within `MAX_TABLE_LINES` lines: when the rows take more, the first rows that
/// fit in `MAX_TABLE_LINES - 1` lines are kept and `hidden` counts the rest (drawn as the `+N`
/// line).
fn limit_table(mut rows: Vec<ContactRow>) -> ContactTable {
    let total: usize = rows.iter().map(ContactRow::lines).sum();
    if total <= MAX_TABLE_LINES {
        return ContactTable { rows, hidden: 0 };
    }
    let mut kept = 0;
    let mut used = 0;
    for row in &rows {
        if used + row.lines() > MAX_TABLE_LINES - 1 {
            break;
        }
        used += row.lines();
        kept += 1;
    }
    let hidden = rows.len() - kept;
    rows.truncate(kept);
    ContactTable { rows, hidden }
}

/// The place of a hand-placed part that the other sheets refer to, with the name it is kept under:
/// the coil `K1/coil` of a contactor or relay (under the device, `K1`) and an auxiliary contact put
/// on the sheet by hand (under its own id). `origin` is where the part is drawn on the sheet
/// `sheet`. `None` for the other parts.
pub(crate) fn placed_xref(
    panel: &Panel,
    key: &str,
    origin: (f32, f32),
    page: &Page,
    sheet: usize,
) -> Option<(String, Xref)> {
    let (id, part) = split_part(key);
    let device = panel.device(id)?;
    let name = match (part, device.kind) {
        (Some(COIL), DeviceKind::Contactor | DeviceKind::Relay) if panel.has_own_coil(device) => id,
        (None, DeviceKind::Aux) => id,
        _ => return None,
    };
    let zone = page.zone(origin.0, origin.1 + HALF_FIELD_H);
    Some((name.to_owned(), Xref { sheet, zone }))
}

/// Draws the coil of a contactor or relay put on the sheet by hand as its own symbol, under the
/// key of the part (`K1/coil`). Its terminals `A1` (top) and `A2` (bottom) are noted in `pins`
/// under the device. `table` is the contact table under the coil (`contact_table`).
pub(crate) fn draw_coil(
    c: &mut Canvas,
    device: &Device,
    key: &str,
    (x, top): (f32, f32),
    table: (&ContactTable, (f32, f32)),
    pins: &mut Pins,
) {
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: key.to_owned(),
        origin: (x, top),
        ports: Vec::new(),
    });
    // A coil put by hand has no `0V` rail under it: its `A2` wire runs down (to a break or to a
    // device), so its table stands lower than in the ladder, clear of that wire's end.
    draw_field_device(c, device, (x, top), &ContactTable::default());
    c.port(item, port("A1", (x, top), Dir::Up));
    c.port(item, port("A2", (x, top + 50.0), Dir::Down));
    c.end();
    pins.insert((device.id.clone(), "A1".to_owned()), ((x, top), Dir::Up));
    pins.insert(
        (device.id.clone(), "A2".to_owned()),
        ((x, top + 50.0), Dir::Down),
    );
    let (table, (dx, dy)) = table;
    let y = top + 50.0 + BREAK_STUB + HAND_TABLE_GAP;
    draw_table_item(c, device, (x + dx, y + dy), table);
}

/// Draws the contact table under a coil as a symbol of its own (`K1/table`), which is moved like
/// the coil; the offset it was moved by is already in `at`.
fn draw_table_item(c: &mut Canvas, device: &Device, at: (f32, f32), table: &ContactTable) {
    if table.rows.is_empty() {
        return;
    }
    c.begin(ItemKind::Symbol {
        view: "control",
        device: part_key(&device.id, TABLE),
        origin: at,
        ports: Vec::new(),
    });
    draw_table(c, at.0, at.1, table);
    c.end();
}

/// Draws one entry of the hand-placed layout on a sheet at `origin`: a device as a box with its
/// terminals (`draw_manual`), or the coil part `K1/coil` of a contactor or relay as its own symbol
/// (`draw_coil`). Other parts are not drawn. A device whose coil is put apart leaves the coil
/// terminals out of its box.
pub(crate) fn draw_placed(
    c: &mut Canvas,
    hand: &Hand,
    key: &str,
    origin: (f32, f32),
    sheet: usize,
    pins: &mut Pins,
) {
    let (panel, layout, refs) = (hand.panel, hand.layout, hand.refs);
    let (id, part) = split_part(key);
    let Some(device) = panel.device(id) else {
        return;
    };
    let coil_device = panel.has_own_coil(device);
    match part {
        None if has_power_symbol(panel, device) => {
            draw_power_symbol(c, hand, device, origin, sheet, pins);
        }
        None if device.kind == DeviceKind::Feed => draw_feed_pins(c, panel, device, origin, pins),
        None if device.kind == DeviceKind::Line => draw_line_symbol(c, hand, device, origin, pins),
        None if device.kind == DeviceKind::Earth => {
            let item = c.begin(ItemKind::Symbol {
                view: "control",
                device: device.id.clone(),
                origin,
                ports: Vec::new(),
            });
            crate::symbols::draw_earth_glyph(&mut *c, origin);
            c.text(
                origin.0 + 10.0,
                origin.1 + 12.0,
                &device.id,
                TEXT_S,
                Align::Left,
                EARTH,
            );
            c.end();
            c.port(item, port("PE", origin, Dir::Up));
            pins.insert((device.id.clone(), "PE".to_owned()), (origin, Dir::Up));
        }
        None if device.kind == DeviceKind::Module => {
            crate::module::draw_module(c, panel, hand.nets, device, origin, pins, true);
        }
        None if matches!(
            device.kind,
            DeviceKind::Motor | DeviceKind::Load | DeviceKind::Terminal
        ) =>
        {
            draw_conductor_symbol(c, hand, device, origin, sheet, pins);
        }
        None => {
            let coil_apart = coil_device && layout.placed.contains_key(&part_key(id, COIL));
            let leave_out: &[&str] = if coil_apart { &["A1", "A2"] } else { &[] };
            draw_manual(c, panel, device, origin, leave_out, pins);
        }
        Some(COIL) if coil_device => {
            let table = contact_table(panel, device, refs.power, refs.coils, hand.nets);
            let shift = layout.shift(&symbol_key("control", &part_key(id, TABLE)));
            draw_coil(c, device, key, origin, (&table, shift), pins);
        }
        Some(_) => {}
    }
}

/// Whether a device put on a sheet by hand is drawn with its symbol of the power sheet: the
/// breakers, fuses, switches, the main contacts of a contactor (of an old relay with poles or a
/// load of its own), and a contact of a relay. Its coil is a part of its own (`K1/coil`).
fn has_power_symbol(panel: &Panel, device: &Device) -> bool {
    match device.kind {
        DeviceKind::Breaker
        | DeviceKind::Rcd
        | DeviceKind::Fuse
        | DeviceKind::Switch
        | DeviceKind::Contactor => true,
        DeviceKind::Relay => device.poles.is_some() || !device.load.is_empty(),
        // A contact not yet bound to a coil is drawn as the contact of a relay, as the palette made it.
        DeviceKind::Aux => device.of.is_empty() || panel.is_relay_contact(device),
        _ => false,
    }
}

/// Draws a device put on the sheet by hand with the symbol the power sheet draws it with: the
/// poles upright, the supply side terminals (`1`, `3`, …) at the top and the load side ones
/// (`2`, `4`, …) at the bottom, noted in `pins`.
fn draw_power_symbol(
    c: &mut Canvas,
    hand: &Hand,
    device: &Device,
    (x, y): (f32, f32),
    sheet: usize,
    pins: &mut Pins,
) {
    let panel = hand.panel;
    let relay_contact = device.kind == DeviceKind::Aux;
    // The terminals in pairs, supply side first: `1`-`2`, `3`-`4`, … or those of the contact.
    let pairs: Vec<(String, String)> = if relay_contact {
        vec![aux_terminals(panel, device)]
    } else {
        terminals_of(panel, device)
            .into_iter()
            .filter(|t| t != "A1" && t != "A2")
            .collect::<Vec<_>>()
            .chunks(2)
            .filter_map(|pair| match pair {
                [a, b] => Some((a.clone(), b.clone())),
                _ => None,
            })
            .collect()
    };
    if pairs.is_empty() {
        return;
    }
    let coil = if relay_contact {
        &device.of
    } else {
        panel.coil_name(device)
    };
    let coil_at = hand.refs.coils.get(coil).map(ToString::to_string);
    let notes = Notes {
        coil_at: coil_at.as_deref(),
        aux: &[],
        sensors: &[],
        sheet,
        pe_top: false,
        terminals: relay_contact.then(|| pairs[0].clone()),
        nc: changeover_nc(panel, device),
        first: 0,
        names: &[],
        bus_to: 0.0,
        run: None,
    };
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (x, y),
        ports: Vec::new(),
    });
    let geo = draw_device(
        c,
        device,
        (x, y),
        pairs.len(),
        panel.supply,
        hand.lang,
        &notes,
    );
    c.end();
    for ((near, far), &px) in pairs.iter().zip(&geo.poles) {
        for (name, py, dir) in [(near, geo.in_y, Dir::Up), (far, geo.out_y, Dir::Down)] {
            c.port(item, port(name, (px, py), dir));
            pins.insert((device.id.clone(), name.clone()), ((px, py), dir));
        }
    }
}

/// Draws a supply feed put on the sheet by hand: not a box but short pins, one for each conductor
/// (`L1`, `L2`, `L3`, `N`, `PE`), with their names and the designation, as the palette shows it.
/// A wire, drawn or worked out, starts at the dot at the top of a pin; all of them are noted in
/// `pins`.
fn draw_feed_pins(
    c: &mut Canvas,
    panel: &Panel,
    device: &Device,
    (x, y): (f32, f32),
    pins: &mut Pins,
) {
    const LEN: f32 = 30.0;
    let names = terminals_of(panel, device);
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (x, y),
        ports: Vec::new(),
    });
    // The pins stand where the poles of a device with the same origin do.
    let x = contacts_x(x);
    for (k, name) in names.iter().enumerate() {
        let px = x + k as f32 * POLE;
        let rgb = if name == "PE" { EARTH } else { INK };
        c.circle(px, y, DOT, THIN, rgb);
        c.line(&[(px, y + DOT), (px, y + LEN)], THIN, rgb);
        c.text(px + 6.0, y + 8.0, name, TEXT_S, Align::Left, rgb);
    }
    c.bold(
        x - 8.0,
        y + 12.0,
        &device.designation(),
        TEXT,
        Align::Right,
        INK,
    );
    c.end();
    for (k, name) in names.iter().enumerate() {
        let at = (x + k as f32 * POLE, y);
        c.port(item, port(name, at, Dir::Up));
        pins.insert((device.id.clone(), name.clone()), (at, Dir::Up));
    }
}

/// Draws a supply line put on the sheet by hand with the symbol the power sheet draws it with:
/// the conductors go down and turn right into their buses. The supply side pin of a conductor is
/// at the top (`L1_in`), the load side one at the bottom (`L1`); both are noted in `pins`.
fn draw_line_symbol(
    c: &mut Canvas,
    hand: &Hand,
    device: &Device,
    (x, y): (f32, f32),
    pins: &mut Pins,
) {
    let panel = hand.panel;
    // The conductors it carries (those of its device), else all of the supply.
    let conductors: Vec<String> = hand
        .nets
        .conductors
        .get(&device.id)
        .cloned()
        .unwrap_or_else(|| {
            mains(panel.supply)
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        });
    if conductors.is_empty() {
        return;
    }
    let names = panel.line_names(device, &conductors);
    let last = contacts_x(x) + (conductors.len() - 1) as f32 * POLE;
    let notes = Notes {
        names: &names,
        bus_to: last + LINE_BUS_LEN,
        ..Notes::default()
    };
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (x, y),
        ports: Vec::new(),
    });
    let geo = draw_device(
        c,
        device,
        (x, y),
        conductors.len(),
        panel.supply,
        hand.lang,
        &notes,
    );
    c.end();
    for (conductor, &px) in conductors.iter().zip(&geo.poles) {
        for (name, py, dir) in [
            (format!("{conductor}{LINE_IN}"), geo.in_y, Dir::Up),
            (conductor.clone(), geo.out_y, Dir::Down),
        ] {
            c.port(item, port(&name, (px, py), dir));
            pins.insert((device.id.clone(), name), ((px, py), dir));
        }
    }
}

/// How far right of its last conductor a supply line put by hand carries its buses.
const LINE_BUS_LEN: f32 = 120.0;

/// Draws a motor, a load or a terminal block put on the sheet by hand with the symbol the power
/// sheet draws it with: the conductors at the top, the earth terminal beside them, all noted in
/// `pins`.
fn draw_conductor_symbol(
    c: &mut Canvas,
    hand: &Hand,
    device: &Device,
    (x, y): (f32, f32),
    sheet: usize,
    pins: &mut Pins,
) {
    let panel = hand.panel;
    let names: Vec<String> = terminals_of(panel, device)
        .into_iter()
        .take_while(|t| t != "PE")
        .collect();
    if names.is_empty() {
        return;
    }
    let notes = Notes {
        coil_at: None,
        aux: &[],
        sensors: &[],
        sheet,
        // A motor or a load shows its earth terminal at the top, a terminal block always does.
        pe_top: device.kind != DeviceKind::Terminal,
        terminals: None,
        nc: None,
        first: panel.terminal_offset(device),
        names: &[],
        bus_to: 0.0,
        run: None,
    };
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (x, y),
        ports: Vec::new(),
    });
    let geo = draw_device(
        c,
        device,
        (x, y),
        names.len(),
        panel.supply,
        hand.lang,
        &notes,
    );
    c.end();
    for (name, &px) in names.iter().zip(&geo.poles) {
        c.port(item, port(name, (px, y), Dir::Up));
        pins.insert((device.id.clone(), name.clone()), ((px, y), Dir::Up));
    }
    if let Some(at) = geo.pe_top {
        c.port(item, port("PE", at, Dir::Up));
        pins.insert((device.id.clone(), "PE".to_owned()), (at, Dir::Up));
    }
}

/// How far above the terminal it goes into the turn of a wire stands (3.5 mm).
const LEVEL_ABOVE: f32 = 14.0;

/// Distance between the parallel runs of wires that go the same way (3 mm).
const LANE_STEP: f32 = 12.0;

/// The offsets of the runs of wires drawn between terminals (key, from, to). Wires that leave one
/// row of terminals for another row, and turn the same way, form a bundle: their runs are spread
/// `LANE_STEP` apart in the order that keeps them from crossing (the wire with the outer start
/// takes the run nearest to its start's row when it turns right, the farthest when left). A lone
/// wire is shifted by its number so that two of them do not lie on one another.
type Route = ((f32, f32), Dir);
fn bundle_lanes(routes: impl Iterator<Item = (String, Route, Route)>) -> HashMap<String, f32> {
    let mut groups: HashMap<(i32, i32, bool), Vec<(f32, String)>> = HashMap::new();
    let mut lanes = HashMap::new();
    for (i, (key, a, b)) in routes.enumerate() {
        let k = (
            a.0 .1.round() as i32,
            b.0 .1.round() as i32,
            b.0 .0 > a.0 .0,
        );
        groups.entry(k).or_default().push((a.0 .0, key.clone()));
        lanes.insert(key, -((i % 5) as f32) * 5.0);
    }
    for ((_, _, right), mut group) in groups {
        if group.len() < 2 {
            continue;
        }
        group.sort_by(|x, y| x.0.total_cmp(&y.0));
        let n = group.len();
        for (rank, (_, key)) in group.into_iter().enumerate() {
            let step = if right { n - 1 - rank } else { rank };
            lanes.insert(key, (step as f32 - (n - 1) as f32) * LANE_STEP);
        }
    }
    lanes
}

/// The route of a wire drawn by hand between two terminals: out of each terminal in its
/// direction, along between them. A wire with `points` goes through them ([`route::through`]);
/// otherwise a route that would cross a symbol (`obstacles`) goes round it when it can.
pub(crate) fn link_route(
    a: ((f32, f32), Dir),
    b: ((f32, f32), Dir),
    lane: f32,
    points: &[(f32, f32)],
    obstacles: &[Bounds],
) -> Vec<(f32, f32)> {
    if !points.is_empty() {
        return route::through(a, b, points);
    }
    let (((ax, ay), da), ((bx, by), db)) = (a, b);
    let level = match (da, db) {
        (Dir::Down, Dir::Down) => ay.max(by) + 14.0 + lane,
        (Dir::Up, Dir::Up) => ay.min(by) - 14.0 - lane,
        // The turn stands right above the element the wire goes to (the offsets of a bundle are
        // zero or negative: further up), so the wire gets shorter as the element is moved up.
        (Dir::Down, Dir::Up) if by - ay > 2.0 * LEVEL_ABOVE => by - LEVEL_ABOVE + lane,
        _ => (ay + by) / 2.0 + lane,
    };
    let standard = vec![(ax, ay), (ax, level), (bx, level), (bx, by)];
    // The symbols are narrowed so that a wire leaving a terminal at the edge does not cross them.
    let symbols: Vec<Bounds> = obstacles.iter().map(|o| o.expand(-EDGE)).collect();
    if crosses(&standard, &symbols) {
        if let Some(round) = detour(a, b, &symbols) {
            return round;
        }
    }
    standard
}

/// The points of a wire drawn as markers: a circle at each bend point, on the sheet (`points` are
/// the bend points of the wire `key`).
pub(crate) fn draw_points(c: &mut Canvas, key: &str, points: &[(f32, f32)]) {
    for (index, &(x, y)) in points.iter().enumerate() {
        c.begin(ItemKind::Point {
            key: key.to_owned(),
            index,
        });
        c.circle(x, y, 3.0, THIN, INK);
        c.dot(x, y, 1.5, INK);
        c.end();
    }
}

/// Clearance of a wire from the symbols it goes round, and the shrink of a symbol that is still
/// not a crossing (3 px and 2 px).
const CLEAR: f32 = 3.0;
const EDGE: f32 = 2.0;
/// Grid of a detour, in units of the page (1 mm), and the margin round the symbols and the points.
const DETOUR_STEP: f32 = 10.0;
const DETOUR_MARGIN: f32 = 40.0;
/// Cost of a turn of a detour, in units of the page; a unit of length costs 100 in the search.
const TURN_COST: u64 = 2000;

/// Whether an axis-aligned polyline runs through the inside of one of the rectangles.
fn crosses(points: &[(f32, f32)], rects: &[Bounds]) -> bool {
    rects.iter().any(|r| {
        let (x1, y1) = r.max();
        points.windows(2).any(|w| {
            let ((ax, ay), (bx, by)) = (w[0], w[1]);
            ax.min(bx) < x1 && ax.max(bx) > r.x && ay.min(by) < y1 && ay.max(by) > r.y
        })
    })
}

/// The point a wire is at, one grid step out of a terminal in its direction.
fn step_out((x, y): (f32, f32), d: Dir) -> (f32, f32) {
    match d {
        Dir::Up => (x, y - DETOUR_STEP),
        Dir::Down => (x, y + DETOUR_STEP),
        Dir::Left => (x - DETOUR_STEP, y),
        Dir::Right => (x + DETOUR_STEP, y),
    }
}

/// The most nodes the detour search grid may have.
const MAX_DETOUR_NODES: f64 = 200_000.0;

/// The coordinates of one axis of the search grid: the grid step from `start` over `lo..=hi`,
/// with `goal` on it too.
fn lattice(start: f32, goal: f32, lo: f32, hi: f32) -> Vec<f32> {
    let k0 = ((lo - start) / DETOUR_STEP).floor() as i32;
    let k1 = ((hi - start) / DETOUR_STEP).ceil() as i32;
    let mut v: Vec<f32> = (k0..=k1)
        .map(|k| start + k as f32 * DETOUR_STEP)
        .chain([goal])
        .collect();
    v.sort_by(f32::total_cmp);
    v.dedup_by(|p, q| (*p - *q).abs() < 0.01);
    v
}

/// A way from terminal `a` to terminal `b` round the rectangles `symbols` on a grid of
/// `DETOUR_STEP`: out of each terminal in its direction, turns cost more than length. `None` when
/// there is none, or the way found still crosses a symbol.
fn detour(
    a: ((f32, f32), Dir),
    b: ((f32, f32), Dir),
    symbols: &[Bounds],
) -> Option<Vec<(f32, f32)>> {
    let ((a_pt, da), (b_pt, db)) = (a, b);
    let (start, goal) = (step_out(a_pt, da), step_out(b_pt, db));
    let mut around = vec![a_pt, b_pt, start, goal];
    for s in symbols {
        around.extend([(s.x, s.y), s.max()]);
    }
    let span = |axis: fn(&(f32, f32)) -> f32| {
        let (lo, hi) = around
            .iter()
            .map(axis)
            .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
        (lo - DETOUR_MARGIN, hi + DETOUR_MARGIN)
    };
    let ((x0, x1), (y0, y1)) = (span(|p| p.0), span(|p| p.1));
    // A grid of a far-off symbol would eat the memory: the plain route stays (also for NaN).
    let nodes = (f64::from(x1 - x0) / f64::from(DETOUR_STEP) + 2.0)
        * (f64::from(y1 - y0) / f64::from(DETOUR_STEP) + 2.0);
    if nodes.is_nan() || nodes > MAX_DETOUR_NODES {
        return None;
    }
    let xs = lattice(start.0, goal.0, x0, x1);
    let ys = lattice(start.1, goal.1, y0, y1);
    let (nx, ny) = (xs.len(), ys.len());
    let at = |v: &[f32], x: f32| v.iter().position(|&u| (u - x).abs() < 0.01);
    let start_node = at(&ys, start.1)? * nx + at(&xs, start.0)?;
    let goal_node = at(&ys, goal.1)? * nx + at(&xs, goal.0)?;
    let blocked: Vec<bool> = (0..nx * ny)
        .map(|n| {
            let p = (xs[n % nx], ys[n / nx]);
            n != start_node && n != goal_node && symbols.iter().any(|s| s.expand(CLEAR).contains(p))
        })
        .collect();
    // Cost in units of 0.01 page units, so that the heap orders integers.
    let scale = |len: f32| (len * 100.0).round() as u64;
    let h = |n: usize| scale((xs[n % nx] - goal.0).abs() + (ys[n / nx] - goal.1).abs());
    // The wire reaches the goal and leaves it for `b` against the direction of `b`.
    let final_dir = match db {
        Dir::Up => Dir::Down,
        Dir::Down => Dir::Up,
        Dir::Left => Dir::Right,
        Dir::Right => Dir::Left,
    };
    // A state is a node and the direction the wire arrives in.
    const DIRS: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
    let mut cost = vec![u64::MAX; nx * ny * 4];
    let mut parent = vec![usize::MAX; nx * ny * 4];
    let mut heap = BinaryHeap::new();
    let first = start_node * 4 + da as usize;
    cost[first] = 0;
    heap.push(Reverse((h(start_node), 0, first)));
    while let Some(Reverse((_, got, state))) = heap.pop() {
        let node = state / 4;
        if node == goal_node {
            let mut chain = vec![state];
            while parent[chain[chain.len() - 1]] != usize::MAX {
                chain.push(parent[chain[chain.len() - 1]]);
            }
            let node_at = |s: &usize| (xs[(s / 4) % nx], ys[(s / 4) / nx]);
            // The stubs out of the terminals may touch their own symbols (a terminal can lie
            // inside the box of its symbol, with the label), the way between the stubs must not.
            let inner = route::corners(&chain.iter().rev().map(node_at).collect::<Vec<_>>());
            if crosses(&inner, symbols) {
                return None;
            }
            let mut route = vec![a_pt];
            route.extend(inner);
            route.push(b_pt);
            let route = route::corners(&route);
            return (route.len() >= 3).then_some(route);
        }
        if got > cost[state] {
            continue;
        }
        let (i, j) = (node % nx, node / nx);
        let arrived = state % 4;
        for nd in DIRS {
            let (di, dj): (isize, isize) = match nd {
                Dir::Up => (0, -1),
                Dir::Down => (0, 1),
                Dir::Left => (-1, 0),
                Dir::Right => (1, 0),
            };
            let (ni, nj) = (i as isize + di, j as isize + dj);
            if ni < 0 || nj < 0 || ni >= nx as isize || nj >= ny as isize {
                continue;
            }
            let (ni, nj) = (ni as usize, nj as usize);
            let next = nj * nx + ni;
            if blocked[next] {
                continue;
            }
            let len = (xs[ni] - xs[i]).abs() + (ys[nj] - ys[j]).abs();
            let mut next_cost = got + scale(len);
            if nd as usize != arrived {
                next_cost += TURN_COST;
            }
            if next == goal_node && nd != final_dir {
                next_cost += TURN_COST;
            }
            let state_next = next * 4 + nd as usize;
            if next_cost < cost[state_next] {
                cost[state_next] = next_cost;
                parent[state_next] = state;
                heap.push(Reverse((next_cost + h(next), next_cost, state_next)));
            }
        }
    }
    None
}

/// The contacts in series with the coil `coil`, in the order of the panel (the order of the
/// wires of the circuit).
fn series_of<'a>(panel: &'a Panel, coil: &Device) -> Vec<&'a Device> {
    if !panel.has_own_coil(coil) {
        return Vec::new();
    }
    panel
        .devices
        .iter()
        .filter(|c| {
            c.kind == DeviceKind::Aux && c.series == coil.id && panel.device(&c.of).is_some()
        })
        .collect()
}

/// The distance between the contacts in series with a coil: `SERIES_STEP`, or less when `n` of
/// them and one more step do not fit between the channel (its bottom at `chan_bottom`) and the coil
/// (its top at `coil_top`), so that they always stay between the two.
fn series_step(n: usize, chan_bottom: f32, coil_top: f32) -> f32 {
    let room = (coil_top - chan_bottom - SERIES_MARGIN).max(0.0);
    SERIES_STEP.min(room / (n + 1) as f32)
}

/// The wire of the circuit that leaves `from` (a device and, when given, its terminal) and
/// arrives at the device `to`.
fn wire_between<'a>(nets: &'a Nets, from: (&str, Option<&str>), to: &str) -> Option<&'a Wire> {
    nets.wires.iter().find(|w| {
        !nets.manual.contains(&w.key())
            && w.from.device == from.0
            && from.1.is_none_or(|t| w.from.terminal == t)
            && w.to.device == to
    })
}

/// Draws one wire of the circuit between two points, as an item, with its number.
#[allow(clippy::too_many_arguments)]
fn draw_wire(
    c: &mut Canvas,
    wire: Option<&Wire>,
    ends: (End, End),
    (from, to): ((f32, f32), (f32, f32)),
    layout: &crab_core::PanelLayout,
) {
    if let Some(w) = wire {
        c.begin(ItemKind::Wire {
            key: w.key(),
            from: ends.0,
            to: ends.1,
        });
    }
    let bends = wire.map_or(&[][..], |w| layout.wire_points(&w.key()));
    let r = route::drop(from, to, 0.0, bends);
    c.line(&r.points, THIN, INK);
    if let Some(w) = wire {
        // Along the wire, left of it (7.1.3.5).
        c.wire_number(&w.label_key(), r.label, &w.number.to_string(), INK);
        c.end();
        draw_points(c, &w.key(), bends);
    }
}

/// A row of the sheets: a terminal of the board, its tag and the device bound to it.
#[derive(Clone)]
struct Row<'a> {
    terminal: &'a str,
    tag: &'a str,
    device: &'a Device,
    /// The motor, load or supply the device serves; `None` for the general circuits.
    load: Option<String>,
}

/// The load a device serves: the motor, load or supply its circuit ends at. A contactor or a
/// relay follows its `load` links; a sensor measures its `of` device; an auxiliary contact serves
/// the load of the device it belongs to; a button serves no load.
fn load_of(panel: &Panel, device: &Device) -> Option<String> {
    let start = match device.kind {
        DeviceKind::Button => return None,
        DeviceKind::Sensor | DeviceKind::Aux => panel.device(&device.of)?,
        _ => device,
    };
    let mut cur = start;
    for _ in 0..LOAD_STEPS {
        if matches!(
            cur.kind,
            DeviceKind::Motor | DeviceKind::Load | DeviceKind::Psu
        ) {
            return Some(cur.id.clone());
        }
        cur = panel.device(&cur.load)?;
    }
    None
}

/// Place of a load in the panel: the rows are ordered by it, the rows without one come last.
fn load_rank(panel: &Panel, load: Option<&str>) -> usize {
    load.and_then(|id| panel.devices.iter().position(|d| d.id == id))
        .unwrap_or(usize::MAX)
}

/// The load all the rows of a sheet serve, if they serve one.
fn shared_load<'a>(rows: &'a [Row]) -> Option<&'a str> {
    let first = rows.first()?.load.as_deref()?;
    rows.iter()
        .all(|r| r.load.as_deref() == Some(first))
        .then_some(first)
}

/// The rows of the sheets, in order. A group of rows of one load (they are next to each other)
/// goes on the sheet with the rows before it when it fits into the columns left; otherwise it
/// starts a new sheet. A group longer than a sheet fills the sheets one after another.
fn pack_rows<'a>(rows: &[Row<'a>], capacity: usize) -> Vec<Vec<Row<'a>>> {
    let mut sheets = Vec::new();
    let mut current: Vec<Row<'a>> = Vec::new();
    for group in rows.chunk_by(|a, b| a.load == b.load) {
        if !current.is_empty() && current.len() + group.len() > capacity {
            sheets.push(std::mem::take(&mut current));
        }
        for row in group {
            if current.len() == capacity {
                sheets.push(std::mem::take(&mut current));
            }
            current.push(row.clone());
        }
    }
    if !current.is_empty() {
        sheets.push(current);
    }
    sheets
}

/// The lines of a column caption: the tag, wrapped at the last space that fits when it is longer
/// than `CAPTION_CHARS`.
fn caption_lines(tag: &str) -> Vec<String> {
    if tag.chars().count() <= CAPTION_CHARS {
        return vec![tag.to_owned()];
    }
    let cut = tag
        .chars()
        .take(CAPTION_CHARS + 1)
        .collect::<Vec<char>>()
        .iter()
        .rposition(|c| *c == ' ')
        .filter(|&i| i > 0)
        .unwrap_or(CAPTION_CHARS);
    let mut second: String = tag
        .chars()
        .skip(cut)
        .collect::<String>()
        .trim_start()
        .to_owned();
    if second.chars().count() > CAPTION_CHARS {
        // The rest is cut to the line with an ellipsis, so that the line is `CAPTION_CHARS` long.
        second = second.chars().take(CAPTION_CHARS - 1).collect::<String>() + "…";
    }
    vec![
        tag.chars()
            .take(cut)
            .collect::<String>()
            .trim_end()
            .to_owned(),
        second,
    ]
}

/// Where a device of the column at `x` stands: its x (moved by hand, kept inside the sheet) and
/// its shift in y.
fn placed(l: &Ladder, device: &Device, x: f32) -> (f32, f32) {
    let (dx, dy) = l.layout.shift(&symbol_key("control", &device.id));
    (x + dx, dy)
}

/// What the columns of a sheet are drawn with: the rails, the document and the places.
struct Ladder<'a> {
    panel: &'a Panel,
    nets: &'a Nets,
    layout: &'a PanelLayout,
    page: &'a Page,
    /// Where the devices stand on the power sheets, and where the coils and contacts are drawn.
    contacts: &'a Xrefs,
    coils: &'a Xrefs,
    /// Y of the `+24V` rail and of the `0V` rail.
    plus: f32,
    zero: f32,
    /// The document number of the sheet.
    sheet: usize,
}

/// A supply wire from `from` straight to the rail at `rail` (`+24V` above the device, `0V` below
/// it), with its number, and the node on the rail.
fn supply_line(
    c: &mut Canvas,
    wire: Option<&Wire>,
    device: &str,
    name: &str,
    from: (f32, f32),
    rail: f32,
) {
    // No automatic wire: the terminal is wired by hand elsewhere (`A2` to `N`), so no tap here.
    let Some(w) = wire else {
        return;
    };
    c.begin(ItemKind::Wire {
        key: w.key(),
        from: End::new(device, name),
        to: End::new(EXTERNAL, name),
    });
    c.line(&[from, (from.0, rail)], THIN, LOW);
    c.dot(from.0, rail, DOT, LOW);
    c.wire_number(
        &w.label_key(),
        (from.0, (from.1 + rail) / 2.0),
        &w.number.to_string(),
        INK,
    );
    c.end();
}

/// The supply wire of a sensor that is wired through a terminal block: the part from the rail to
/// the terminal and the part from the terminal to the sensor, with the terminal drawn between
/// them (`X1:B1+`). Without the two wires of the block nothing is drawn.
fn supply_via(
    c: &mut Canvas,
    nets: &Nets,
    block: &str,
    pin: &str,
    name: &str,
    from: (f32, f32),
    rail: f32,
) {
    let into = nets
        .wires
        .iter()
        .find(|w| w.to.device == block && w.to.terminal == pin);
    let out = nets
        .wires
        .iter()
        .find(|w| w.from.device == block && w.from.terminal == pin);
    let (Some(into), Some(out)) = (into, out) else {
        return;
    };
    let x = from.0;
    let mid = (from.1 + rail) / 2.0;
    let toward_rail = if rail < from.1 { -1.0 } else { 1.0 };
    // The rail side: from the terminal to the rail.
    c.begin(ItemKind::Wire {
        key: into.key(),
        from: End::new(block, pin),
        to: End::new(EXTERNAL, name),
    });
    c.line(&[(x, mid + toward_rail * DOT), (x, rail)], THIN, LOW);
    c.dot(x, rail, DOT, LOW);
    c.wire_number(
        &into.label_key(),
        (x, (mid + rail) / 2.0),
        &into.number.to_string(),
        INK,
    );
    c.end();
    // The sensor side: from the sensor to the terminal.
    c.begin(ItemKind::Wire {
        key: out.key(),
        from: End::new(block, pin),
        to: End::new(&out.to.device, &out.to.terminal),
    });
    c.line(&[from, (x, mid - toward_rail * DOT)], THIN, LOW);
    c.wire_number(
        &out.label_key(),
        (x, (from.1 + mid) / 2.0),
        &out.number.to_string(),
        INK,
    );
    c.end();
    c.circle(x, mid, DOT, THIN, INK);
    c.text(
        x + 8.0,
        mid + 4.0,
        &format!("{block}:{pin}"),
        TEXT_S,
        Align::Left,
        INK,
    );
}

/// Where the note under the `0V` rail stands and how it is aligned: at the left of the body when
/// its text ends before `first_x` (the left edge of the table of the first column, under it),
/// else right-aligned at the right end of the rail.
fn note_place(page: &Page, lines: &[String], first_x: Option<f32>) -> (f32, Align) {
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let left = page.x0() + NOTE_DX;
    let end = left + longest as f32 * NOTE_CHAR_W;
    if first_x.is_none_or(|x| end + NOTE_GAP <= x) {
        (left, Align::Left)
    } else {
        (page.x1() - TAIL, Align::Right)
    }
}

/// The caption under a column: the tag, as a text that can be moved.
fn draw_caption(c: &mut Canvas, device: &Device, x: f32, last: f32, tag: &str) {
    c.begin_label(&label_key(&device.id, "column"));
    let lines = caption_lines(tag);
    let n = lines.len();
    for (i, line) in lines.iter().enumerate() {
        let y = last - n.saturating_sub(1).saturating_sub(i) as f32 * CAPTION_LINE_H;
        c.text(x, y, line, TEXT_S, Align::Center, INK);
    }
    c.end_label();
}

/// Draws a column of a device that is an output: the channel of its terminal stands under the
/// `+24V` rail (not joined to it), the contacts in series with the coil go down to it, and the
/// coil stands above the `0V` rail, with its table under the rail.
fn draw_output(c: &mut Canvas, l: &Ladder, row: &Row, x: f32, pins: &mut Pins, places: &mut Xrefs) {
    let (device, terminal) = (row.device, row.terminal);
    let (sx, dy) = placed(l, device, x);
    let chan_top = l.plus + OUT_CHANNEL_DY;
    let chan_bottom = chan_top + CHANNEL_H;
    let (term, dir) = draw_channel(c, terminal, row.tag, (x, chan_top), Dir::Down);
    pins.insert((BOARD.to_owned(), terminal.to_owned()), (term, dir));

    let sy = l.zero - COIL_FOOT - COIL_H + dy;
    // A coil put by hand is drawn as its own symbol (`draw_hand`): here the channel and the
    // contacts in series stay, with the wires between them; the coil, its table and its wires
    // into `A1` and from `A2` are left out.
    let coil_apart = l.layout.placed.contains_key(&part_key(&device.id, COIL));

    // The signal: from the channel, through the contacts in series, down to the coil.
    let series = series_of(l.panel, device);
    let step = series_step(series.len(), chan_bottom, sy);
    let mut from_end = End::new(BOARD, terminal);
    let mut from_pt = (x, chan_bottom + DOT);
    let mut from_dev: (String, Option<String>) = (BOARD.to_owned(), Some(terminal.to_owned()));
    for (j, contact) in series.iter().enumerate() {
        let (near, far) = aux_terminals(l.panel, contact);
        let nc = changeover_nc(l.panel, contact);
        let (cdx, cdy) = l.layout.shift(&symbol_key("control", &contact.id));
        let cx = x + cdx;
        let cy = (sy - (series.len() - j) as f32 * step + cdy).max(chan_bottom + SERIES_MARGIN);
        let citem = c.begin(ItemKind::Symbol {
            view: "control",
            device: contact.id.clone(),
            origin: (cx, cy),
            ports: Vec::new(),
        });
        let parent_at = l.contacts.get(&contact.of).map(ToString::to_string);
        // The signal comes in at the top (the first terminal) and leaves at the bottom.
        draw_aux_field(
            c,
            &contact.of,
            contact.form,
            (cx, cy),
            (&near, &far),
            parent_at.as_deref(),
            nc.as_deref(),
        );
        c.end();
        c.port(citem, port("up", (cx, cy), Dir::Up));
        c.port(citem, port("down", (cx, cy + AUX_H), Dir::Down));
        pins.insert((contact.id.clone(), near.clone()), ((cx, cy), Dir::Up));
        pins.insert(
            (contact.id.clone(), far.clone()),
            ((cx, cy + AUX_H), Dir::Down),
        );
        places.insert(
            contact.id.clone(),
            Xref {
                sheet: l.sheet,
                zone: l.page.zone(cx, cy + HALF_FIELD_H),
            },
        );
        let wire = wire_between(l.nets, (&from_dev.0, from_dev.1.as_deref()), &contact.id);
        draw_wire(
            c,
            wire,
            (from_end, End::new(&contact.id, "up")),
            (from_pt, (cx, cy - DOT)),
            l.layout,
        );
        from_end = End::new(&contact.id, "down");
        from_pt = (cx, cy + AUX_H + DOT);
        from_dev = (contact.id.clone(), Some(far));
    }
    if coil_apart {
        return;
    }
    let table = contact_table(l.panel, device, l.contacts, l.coils, l.nets);
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (sx, sy),
        ports: Vec::new(),
    });
    let field = draw_field_device(c, device, (sx, sy), &ContactTable::default());
    c.end();
    let (tdx, tdy) = l
        .layout
        .shift(&symbol_key("control", &part_key(&device.id, TABLE)));
    draw_table_item(c, device, (sx + tdx, l.zero + TABLE_DY + tdy), &table);
    let Some(field) = field else {
        return;
    };
    let terminal_of = |p: &str| terminal_of_port(l.panel, device, p);
    c.port(item, port("signal", field.signal, Dir::Up));
    pins.insert(
        (device.id.clone(), terminal_of("signal")),
        (field.signal, Dir::Up),
    );
    places.insert(
        device.id.clone(),
        Xref {
            sheet: l.sheet,
            zone: l.page.zone(sx, sy + HALF_FIELD_H),
        },
    );

    let signal = if series.is_empty() {
        find_wire(l.nets, BOARD, terminal)
    } else {
        wire_between(l.nets, (&from_dev.0, from_dev.1.as_deref()), &device.id)
    };
    draw_wire(
        c,
        signal,
        (from_end, End::new(&device.id, "signal")),
        (from_pt, (sx, sy - DOT)),
        l.layout,
    );

    // The `0V` wire from the foot of the coil down to the rail.
    let (_, minus_terminal) = bus_terminals(l.panel, device);
    if let Some((mx, my)) = field.minus {
        c.port(item, port("minus", (mx, my), Dir::Down));
        pins.insert(
            (device.id.clone(), terminal_of("minus")),
            ((mx, my), Dir::Down),
        );
        let wire = find_wire(l.nets, &device.id, &minus_terminal);
        supply_line(c, wire, &device.id, "minus", (mx, my + DOT), l.zero);
    }
}

/// Draws a column of a device that is an input: the contact, the button or the sensor stands
/// under the `+24V` rail (the sensor in the middle) and its signal goes down to the channel of its
/// terminal, which stands above the `0V` rail (not joined to it).
fn draw_input(c: &mut Canvas, l: &Ladder, row: &Row, x: f32, pins: &mut Pins, places: &mut Xrefs) {
    let (device, terminal) = (row.device, row.terminal);
    let (sx, dy) = placed(l, device, x);
    let sensor = device.kind == DeviceKind::Sensor;
    let sy = if sensor {
        // The sensor stands in the middle of the body.
        (l.plus + l.zero) / 2.0 - HALF_FIELD_H + dy
    } else {
        l.plus + INPUT_DY + dy
    };
    // The channel is part of the board: it stays in its column when the device is moved.
    let chan_x = if sensor { x - SENSOR_SIGNAL_DX } else { x };
    let chan_top = l.zero - IN_CHANNEL_DY;
    let (term, dir) = draw_channel(c, terminal, row.tag, (chan_x, chan_top), Dir::Up);
    pins.insert((BOARD.to_owned(), terminal.to_owned()), (term, dir));
    // A device put by hand is drawn as its own symbol (`draw_hand`): the ladder keeps the channel
    // only, and the wires of the device are drawn the general way.
    if l.layout.placed.contains_key(&device.id) {
        return;
    }

    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (sx, sy),
        ports: Vec::new(),
    });
    let field: Option<Field> = match device.kind {
        DeviceKind::Aux => {
            let (near, far) = aux_terminals(l.panel, device);
            let nc = changeover_nc(l.panel, device);
            let parent_at = l.contacts.get(&device.of).map(ToString::to_string);
            // The `+24V` terminal is the top one, the signal leaves at the bottom.
            draw_aux_field(
                c,
                &device.of,
                device.form,
                (sx, sy),
                (&near, &far),
                parent_at.as_deref(),
                nc.as_deref(),
            );
            Some(Field {
                signal: (sx, sy + AUX_H),
                plus: Some((sx, sy)),
                minus: None,
            })
        }
        _ => draw_field_device(c, device, (sx, sy), &ContactTable::default()),
    };
    c.end();
    let Some(field) = field else {
        return;
    };
    let terminal_of = |p: &str| terminal_of_port(l.panel, device, p);
    c.port(item, port("signal", field.signal, Dir::Down));
    pins.insert(
        (device.id.clone(), terminal_of("signal")),
        (field.signal, Dir::Down),
    );
    places.insert(
        device.id.clone(),
        Xref {
            sheet: l.sheet,
            zone: l.page.zone(sx, sy + HALF_FIELD_H),
        },
    );

    // The signal wire: from the device down to the channel.
    let signal = find_wire(l.nets, BOARD, terminal);
    draw_wire(
        c,
        signal,
        (End::new(BOARD, terminal), End::new(&device.id, "signal")),
        (
            (field.signal.0, field.signal.1 + DOT),
            (chan_x, chan_top - DOT),
        ),
        l.layout,
    );

    // The supply wires: the `+24V` terminal up to the rail, the `0V` one down to the rail.
    let (plus_terminal, minus_terminal) = bus_terminals(l.panel, device);
    if let Some(p) = field.plus {
        c.port(item, port("plus", p, Dir::Up));
        pins.insert((device.id.clone(), terminal_of("plus")), (p, Dir::Up));
        match via_pin(l.panel, device, "+") {
            Some((block, pin)) => {
                supply_via(c, l.nets, &block, &pin, "+24V", (p.0, p.1 - DOT), l.plus);
            }
            None => {
                let wire = find_wire(l.nets, &device.id, &plus_terminal);
                supply_line(c, wire, &device.id, "plus", (p.0, p.1 - DOT), l.plus);
            }
        }
    }
    if let Some(m) = field.minus {
        c.port(item, port("minus", m, Dir::Down));
        pins.insert((device.id.clone(), terminal_of("minus")), (m, Dir::Down));
        match via_pin(l.panel, device, "-") {
            Some((block, pin)) => {
                supply_via(c, l.nets, &block, &pin, "0V", (m.0, m.1 + DOT), l.zero);
            }
            None => {
                let wire = find_wire(l.nets, &device.id, &minus_terminal);
                supply_line(c, wire, &device.id, "minus", (m.0, m.1 + DOT), l.zero);
            }
        }
    }
}

/// The terminal block and its terminal (`B1+`) a sensor is wired through for its `+` or `-`
/// terminal; none when it is wired straight.
fn via_pin(panel: &Panel, device: &Device, side: &str) -> Option<(String, String)> {
    if device.kind != DeviceKind::Sensor || device.via.is_empty() {
        return None;
    }
    let block = panel.device(&device.via)?;
    (block.kind == DeviceKind::Terminal).then(|| (block.id.clone(), format!("{}{side}", device.id)))
}

/// Draws the column of `row` at `x`: an output or an input, with its channel and its wires.
fn draw_column(c: &mut Canvas, l: &Ladder, row: &Row, x: f32, pins: &mut Pins, places: &mut Xrefs) {
    if matches!(row.device.kind, DeviceKind::Contactor | DeviceKind::Relay) {
        draw_output(c, l, row, x, pins, places);
    } else {
        draw_input(c, l, row, x, pins, places);
    }
}

/// The control sheets of the panel. With no terminal of the board bound there are none, unless devices
/// are put on control sheets by hand: then the sheets they need have the rails only.
///
/// The first sheet has the document number `first`; `contacts` says where the contacts of the coils
/// are drawn on the power sheets, `coils` where the coils and the auxiliary contacts are drawn (the
/// references under the coils). Returns the sheets and the place of every device drawn.
#[allow(clippy::too_many_arguments)]
pub fn control_sheets(
    project: &Project,
    nets: &Nets,
    lang: Lang,
    first: usize,
    contacts: &Xrefs,
    coils: &Xrefs,
    terminals: &TerminalXrefs,
    general: Option<&DrawnWires>,
    page: &Page,
) -> (Vec<Sheet>, Xrefs, TerminalXrefs) {
    let panel = &project.panel;
    let layout = &project.panel_layout;
    let column_x0 = page.x0() + COLUMN_DX;
    let plus = page.y0() + PLUS_RAIL_DY;
    let zero = page.y1() - ZERO_RAIL_DY;
    // Columns on a sheet.
    let capacity = (((page.x1() - column_x0 - COLUMN_RIGHT_ROOM) / PITCH) as usize).max(1);
    let mut rows: Vec<Row> = nets
        .board_terminals
        .iter()
        .filter_map(|t| {
            let device = panel.device(&t.device)?;
            Some(Row {
                terminal: &t.terminal,
                tag: &t.tag,
                device,
                load: load_of(panel, device),
            })
        })
        .collect();
    // The rows of one load next to each other, in the order of the panel of the load.
    rows.sort_by_key(|r| load_rank(panel, r.load.as_deref()));
    // The generator's devices are drawn on the sheets; a hand placement of a device the generator
    // draws is not drawn again.
    let generated_here = generated_on_control(panel, layout, nets);
    let sheet_rows: Vec<Vec<Row>> = if rows.is_empty() {
        vec![Vec::new(); hand_control_count(project, &generated_here)]
    } else {
        pack_rows(&rows, capacity)
    };
    if sheet_rows.is_empty() {
        return (Vec::new(), Xrefs::new(), TerminalXrefs::new());
    }
    // Where the 24 V come from: the device that feeds the rail.
    let source = nets
        .wires
        .iter()
        .find(|w| w.class == WireClass::Control && w.from.terminal == "+24V")
        .map(|w| w.from.device.as_str());
    let note = match source {
        None | Some(EXTERNAL) => lang
            .pick(
                "Питание 24 В: внешний источник",
                "24 V supply: external source",
            )
            .to_owned(),
        Some(device) => {
            let at = contacts
                .get(device)
                .map_or_else(String::new, |at| format!(" ({at})"));
            format!(
                "{} -{device}{at}",
                lang.pick("Питание 24 В:", "24 V supply:")
            )
        }
    };
    // The note is two lines: the name of the supply, then its source.
    let note_lines: Vec<String> = match note.split_once(": ") {
        Some((head, tail)) => vec![format!("{head}:"), tail.to_owned()],
        None => vec![note],
    };

    let total = sheet_rows.len();
    // Devices the generator draws here or on the power sheets: a hand placement of them is not drawn.
    let mut generated = generated_here;
    generated.extend(contacts.keys().cloned());
    let mut sheets = Vec::new();
    let mut places = Xrefs::new();
    let mut drawn = TerminalXrefs::new();
    // The rails run from the left of the body to the right edge, with the references to the
    // neighbouring sheets at their ends.
    let (from, to) = (page.x0() + RAIL_DX, page.x1() - TAIL);
    for (index, chunk) in sheet_rows.iter().enumerate() {
        let id = SheetId::Control(index);
        let sheet_no = first + index;
        let mut c = Canvas::new();
        c.use_labels(layout);
        c.set_sheet(&format!("c{index}"));
        let ladder = Ladder {
            panel,
            nets,
            layout,
            page,
            contacts,
            coils,
            plus,
            zero,
            sheet: sheet_no,
        };
        let mut pins: Pins = HashMap::new();
        for (i, row) in chunk.iter().enumerate() {
            let x = column_x0 + PITCH / 2.0 + i as f32 * PITCH;
            draw_column(&mut c, &ladder, row, x, &mut pins, &mut places);
            draw_caption(&mut c, row.device, x, page.y1() - CAPTION_DY, row.tag);
        }

        // The rails of the sheet, for the hand wires to join (drawn below).
        let rails: Rails = [(plus, "+24V"), (zero, "0V")]
            .into_iter()
            .map(|(y, name)| (name.to_owned(), Rail { y, from, to }))
            .collect();
        // The devices put on the sheet by hand, then the wires drawn by hand between terminals.
        let hand = Hand {
            panel,
            layout,
            nets,
            page,
            refs: Refs {
                power: contacts,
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
            &hand,
            id,
            total.saturating_sub(1),
            sheet_no,
            &mut pins,
            &mut places,
        );
        note_terminals(&mut drawn, page, sheet_no, &pins);

        let sheet_of = |i: usize| Elsewhere { sheet: first + i };
        let style = bus::Style {
            width: THIN,
            rgb: LOW,
            bold: true,
            riser: None,
        };
        let (prev, next) = (
            index.checked_sub(1).map(sheet_of),
            (index + 1 < total).then(|| sheet_of(index + 1)),
        );
        for (y, name) in [(plus, "+24V"), (zero, "0V")] {
            bus::draw(&mut c, page, y, (from, to), name, &style, prev, next);
        }
        // The note stands under the `0V` rail at the left, unless the table of the first column is
        // there (from its left edge); then at the right end of the rail.
        let first_x = chunk
            .first()
            .map(|row| placed(&ladder, row.device, column_x0 + PITCH / 2.0).0 - TABLE_LEFT_ROOM);
        let note_at = note_place(page, &note_lines, first_x);
        for (k, line) in note_lines.iter().enumerate() {
            c.text(
                note_at.0,
                zero + NOTE_DY + k as f32 * CAPTION_LINE_H,
                line,
                TEXT_S,
                note_at.1,
                WEAK,
            );
        }

        // The title: the load the columns serve, else the default one.
        let base = match shared_load(chunk) {
            Some(load) => format!("{} -{load}", lang.pick("Управление", "Control")),
            None => lang.pick("Цепи управления", "Control circuits").to_owned(),
        };
        let default = if total > 1 {
            format!("{base} ({}/{total})", index + 1)
        } else {
            base
        };
        let caption = layout.caption(id).map_or(default, str::to_owned);
        crate::power::draw_feed_mark(&mut c, panel, page);
        crate::texts::draw_texts(&mut c, layout, id);
        sheets.push(Sheet::new(Some(id), caption, c));
    }
    (sheets, places, drawn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_second_caption_line_is_cut_with_an_ellipsis() {
        let lines = caption_lines("Датчик уровня верхнего бака резервный");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].chars().count(), CAPTION_CHARS, "{lines:?}");
        assert!(lines[1].ends_with('…'), "{lines:?}");
    }

    #[test]
    fn a_short_caption_is_one_line() {
        assert_eq!(caption_lines("K1"), vec!["K1".to_owned()]);
    }

    #[test]
    fn a_contact_table_keeps_eight_lines_and_counts_the_rest() {
        let row = |i: usize| ContactRow {
            near: format!("{i}1"),
            far: format!("{i}2"),
            form: ContactForm::No,
            changeover: None,
            at: None,
        };
        let rows: Vec<ContactRow> = (0..10).map(row).collect();
        // Seven rows and the line `+3` make the eighth line.
        let shown = limit_table(rows.clone());
        assert_eq!(shown.rows.len(), MAX_TABLE_LINES - 1);
        assert_eq!(shown.hidden, 3);
        assert_eq!(shown.rows.last(), Some(&row(6)));
        let full = limit_table(rows[..MAX_TABLE_LINES].to_vec());
        assert_eq!((full.rows.len(), full.hidden), (MAX_TABLE_LINES, 0));
    }

    #[test]
    fn a_changeover_row_counts_two_lines() {
        let plain = |i: usize| ContactRow {
            near: format!("{i}3"),
            far: format!("{i}4"),
            form: ContactForm::No,
            changeover: None,
            at: None,
        };
        let changeover = ContactRow {
            near: "11".to_owned(),
            far: "14".to_owned(),
            form: ContactForm::Changeover,
            changeover: Some("12".to_owned()),
            at: None,
        };
        assert_eq!(changeover.lines(), 2);
        // The changeover and six rows fill the eight lines: nothing is left out.
        let mut rows = vec![changeover.clone()];
        rows.extend((1..=6).map(plain));
        let full = limit_table(rows.clone());
        assert_eq!((full.rows.len(), full.hidden), (7, 0));
        // One row more: the changeover and five rows stay, `+2` is the eighth line.
        rows.push(plain(7));
        let shown = limit_table(rows);
        assert_eq!(shown.rows.len(), 6);
        assert_eq!(shown.hidden, 2);
        assert_eq!(shown.rows[0], changeover);
    }
}

#[cfg(test)]
mod lane_tests {
    use super::*;

    fn wire(i: usize, ax: f32, bx: f32) -> (String, Route, Route) {
        (
            format!("w{i}"),
            ((ax, 0.0), Dir::Down),
            ((bx, 100.0), Dir::Up),
        )
    }

    /// Wires turning right: the leftmost one runs lowest, so no run crosses another's drop.
    #[test]
    fn a_bundle_turning_right_is_spread_in_the_order_that_does_not_cross() {
        let lanes = bundle_lanes((0..3).map(|i| wire(i, i as f32 * 20.0, 200.0 + i as f32 * 20.0)));
        assert!(lanes["w0"] > lanes["w1"] && lanes["w1"] > lanes["w2"]);
        assert_eq!(lanes["w0"] - lanes["w1"], LANE_STEP);
    }

    /// Turning left the order is the other way round.
    #[test]
    fn a_bundle_turning_left_is_spread_the_other_way() {
        let lanes = bundle_lanes((0..3).map(|i| wire(i, 200.0 + i as f32 * 20.0, i as f32 * 20.0)));
        assert!(lanes["w0"] < lanes["w1"] && lanes["w1"] < lanes["w2"]);
    }

    /// Without points the level of the turn is worked out from the terminals and the bundle.
    #[test]
    fn a_wire_without_points_turns_by_its_terminals() {
        let a = ((0.0, 0.0), Dir::Down);
        let b = ((50.0, 100.0), Dir::Up);
        // The turn is right above the terminal it goes to, the bundle offset takes it further up.
        assert_eq!(link_route(a, b, 0.0, &[], &[])[1].1, 100.0 - LEVEL_ABOVE);
        assert_eq!(
            link_route(a, b, -12.0, &[], &[])[1].1,
            100.0 - LEVEL_ABOVE - 12.0
        );
        // Too close for that: the turn stands midway.
        let near = ((50.0, 20.0), Dir::Up);
        assert_eq!(link_route(a, near, 0.0, &[], &[])[1].1, 10.0);
    }

    /// A wire with points goes through them, and no symbol moves its route.
    #[test]
    fn a_wire_with_points_goes_through_them() {
        let a = ((0.0, 0.0), Dir::Down);
        let b = ((50.0, 100.0), Dir::Up);
        let point = (20.0, 40.0);
        let route = link_route(a, b, 0.0, &[point], &[]);
        assert!(route.contains(&point), "{route:?}");
        assert_eq!(route, route::through(a, b, &[point]));
    }

    /// A wire between two terminals on one vertical, with a symbol between them, goes round it;
    /// the way round is clear of the symbol and leaves and enters the terminals along their
    /// directions.
    #[test]
    fn a_wire_goes_round_a_symbol_between_its_terminals() {
        let a = ((0.0, 0.0), Dir::Down);
        let b = ((0.0, 100.0), Dir::Up);
        let symbol = Bounds::from_min_max(-20.0, 30.0, 20.0, 60.0);
        let route = link_route(a, b, 0.0, &[], &[symbol]);
        let narrow = [symbol.expand(-EDGE)];
        assert!(!crosses(&route, &narrow), "{route:?}");
        assert_eq!(route.first(), Some(&(0.0, 0.0)));
        assert_eq!(route.last(), Some(&(0.0, 100.0)));
        assert!(
            route[1].0 == 0.0 && route[1].1 > 0.0,
            "leaves downwards: {route:?}"
        );
        // Without the symbol the wire is the straight line.
        assert_eq!(link_route(a, b, 0.0, &[], &[]).len(), 4);
    }
}
