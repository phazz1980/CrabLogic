//! Hit-testing of the sheets of the panel: what a mouse press on a sheet grabs, which terminal,
//! wire or supply line is under a point. The egui editor and the web editor share it.
//!
//! Points are in units of the page (a quarter of a millimetre, y down), as [`Op`]. The tolerance is
//! in the same units.

use crab_core::{bus_key, symbol_key, Library, Panel, Project, WireEnd};

use crate::control::terminal_of_port;
use crate::power::{rows_key, run_key, turn_key};
use crate::{find_ref, level_index, Align, Document, Item, ItemKind, Op, Sheet};

/// A rectangle in the units of the page: its corner and its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Bounds {
    /// The rectangle between two corners.
    pub fn from_min_max(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    /// The bounding box of some points; `None` for no points.
    pub fn from_points(points: &[(f32, f32)]) -> Option<Self> {
        let (&first, rest) = points.split_first()?;
        let (mut min, mut max) = (first, first);
        for &(x, y) in rest {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        }
        Some(Self::from_min_max(min.0, min.1, max.0, max.1))
    }

    /// The far corner (right and bottom).
    pub fn max(&self) -> (f32, f32) {
        (self.x + self.w, self.y + self.h)
    }

    /// Whether the point is inside, the edges included.
    pub fn contains(&self, (px, py): (f32, f32)) -> bool {
        let (x1, y1) = self.max();
        self.x <= px && px <= x1 && self.y <= py && py <= y1
    }

    /// The rectangle grown by `d` on every side.
    pub fn expand(&self, d: f32) -> Self {
        Self {
            x: self.x - d,
            y: self.y - d,
            w: self.w + 2.0 * d,
            h: self.h + 2.0 * d,
        }
    }

    /// The smallest rectangle holding both.
    pub fn union(&self, other: &Self) -> Self {
        let (a, b) = (self.max(), other.max());
        Self::from_min_max(
            self.x.min(other.x),
            self.y.min(other.y),
            a.0.max(b.0),
            a.1.max(b.1),
        )
    }

    /// Whether the two rectangles touch or overlap.
    pub fn intersects(&self, other: &Self) -> bool {
        let (a, b) = (self.max(), other.max());
        self.x <= b.0 && other.x <= a.0 && self.y <= b.1 && other.y <= a.1
    }
}

/// Modifier keys held during a press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// Only a free text answers a press: it is taken and moved. Nothing else is grabbed.
    pub shift: bool,
    /// The end of a wire is taken to another terminal.
    pub ctrl: bool,
}

/// What a mouse press on a sheet grabs. The variants `Ref`, `BusEnd` and `Wire` are picks.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// A terminal of a control or board symbol, wired as `device:port`.
    Port {
        device: String,
        port: String,
        x: f32,
        y: f32,
    },
    /// The middle segment of a wire, at the height `y`.
    Bend { key: String, y: f32 },
    /// The horizontal jog at the start (`start`) or at the end of a wire, at the height `y`: it
    /// moves up and down by hand.
    JogLevel { key: String, start: bool, y: f32 },
    /// The vertical segment at one end of a wire (`start`), or both ends (`both`), at `x`.
    Jog {
        key: String,
        start: bool,
        both: bool,
        x: f32,
    },
    /// A text of the sheet whose layout key is not a free text (a device name, a number).
    Label { key: String },
    /// A free text (`specs/panel-text`).
    Text { id: u32 },
    /// A symbol of the device on the view `view` (`power`, `control`), moved by the layout `key`.
    Symbol {
        device: String,
        view: &'static str,
        key: String,
    },
    /// A wire, picked (its key `K1:2>M1:L1`).
    Wire { key: String },
    /// A supply line (the `k`-th conductor of the power sheet `index`), moved up and down.
    Bus { index: usize, k: usize, key: String },
    /// The end reference of a supply line: the sheet (number from 1) it is carried on to.
    BusEnd { index: usize, k: usize, to: usize },
    /// The rows of a supply line device, moved by the layout `key`.
    LineRow { device: String, key: String },
    /// A reference (`/3.C4`) in a text: the sheet it names (from 0; the sheet of the press when
    /// the reference names none) and the zone.
    Ref { sheet: usize, zone: String },
    /// An end of a wire taken to another terminal (only with Ctrl held, see [`Mods`]).
    WireEnd {
        key: String,
        end: WireEnd,
        x: f32,
        y: f32,
    },
}

/// The rectangle an operation covers, in the units of the page. Text is measured roughly: the
/// width of a character is half its size.
pub fn op_bounds(op: &Op) -> Option<Bounds> {
    let rect = Bounds::from_min_max;
    match op {
        Op::Line { points, .. } => Bounds::from_points(points),
        Op::Rect { x, y, w, h, .. } => Some(rect(*x, *y, x + w, y + h)),
        Op::Circle { x, y, r, .. } | Op::Dot { x, y, r, .. } => {
            Some(rect(x - r, y - r, x + r, y + r))
        }
        Op::Text {
            x,
            y,
            text,
            size,
            align,
            vertical,
            ..
        } => {
            let w = text.chars().count() as f32 * size * 0.5;
            let (a, b) = match align {
                Align::Left => (0.0, w),
                Align::Center => (-w / 2.0, w / 2.0),
                Align::Right => (-w, 0.0),
            };
            Some(if *vertical {
                // Turned counter-clockwise: it runs up from `y`.
                rect(x - size / 2.0, y - b, x + size / 2.0, y - a)
            } else {
                rect(x + a, y - size / 2.0, x + b, y + size / 2.0)
            })
        }
    }
}

/// The reference (`/3.C4`) written at the point `p` of the sheet: the sheet it names (`None`: the
/// one it is on) and the zone.
pub fn ref_at(sheet: &Sheet, p: (f32, f32)) -> Option<(Option<usize>, String)> {
    sheet.ops.iter().rev().find_map(|op| match op {
        Op::Text { text, .. } if op_bounds(op).is_some_and(|r| r.contains(p)) => find_ref(text),
        _ => None,
    })
}

/// The rectangle of all the operations of an item.
pub fn item_bounds(sheet: &Sheet, item: &Item) -> Option<Bounds> {
    item.ops
        .iter()
        .filter_map(|&i| sheet.ops.get(i).and_then(op_bounds))
        .reduce(|a, b| a.union(&b))
}

/// Whether the item is the contact table of a coil (`K1/table`): it is moved with Shift held, like
/// a text, and does not take the clicks of the symbols.
pub fn is_table(item: &Item) -> bool {
    item.device()
        .is_some_and(|d| crab_core::split_part(d).1 == Some("table"))
}

/// The symbol under a point of the page, the topmost one.
pub fn symbol_at(sheet: &Sheet, p: (f32, f32)) -> Option<&Item> {
    sheet.items.iter().rev().find(|item| {
        matches!(item.kind, ItemKind::Symbol { .. })
            && !is_table(item)
            && item_bounds(sheet, item).is_some_and(|r| r.expand(4.0).contains(p))
    })
}

/// The contact table under a point of the page.
pub fn table_at(sheet: &Sheet, p: (f32, f32)) -> Option<&Item> {
    sheet.items.iter().rev().find(|item| {
        is_table(item) && item_bounds(sheet, item).is_some_and(|r| r.expand(4.0).contains(p))
    })
}

/// The end reference of a supply line under a point: the power sheet it is on, the conductor and
/// the sheet it goes on to (the reference right of the line, not the one at its start).
pub fn bus_end_at(sheet: &Sheet, p: (f32, f32), page_w: f32) -> Option<(usize, usize, usize)> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Bus { index, k } = &item.kind else {
            return None;
        };
        item.ops.iter().find_map(|&o| {
            let op = sheet.ops.get(o)?;
            let Op::Text { text, x, .. } = op else {
                return None;
            };
            let (Some(target), _) = find_ref(text)? else {
                return None;
            };
            (*x > page_w / 2.0 && op_bounds(op)?.expand(3.0).contains(p))
                .then_some((*index, *k, target))
        })
    })
}

/// How many times the usual reach of the mouse a terminal is grabbed from and dropped on.
pub const GRAB: f32 = 2.0;

/// The terminal of a control sheet under a point of the page: the device, the terminal and where
/// it is.
pub fn port_at(
    sheet: &Sheet,
    panel: &Panel,
    p: (f32, f32),
    tolerance: f32,
) -> Option<(String, String, (f32, f32))> {
    // The nearest terminal within the reach: the reach is wide, so two may be in it.
    sheet
        .items
        .iter()
        .filter_map(|item| {
            let ItemKind::Symbol {
                view,
                device,
                ports,
                ..
            } = &item.kind
            else {
                return None;
            };
            if *view != "control" && *view != "board" && *view != "power" {
                return None;
            }
            ports
                .iter()
                // On a power sheet the ports named as terminals count (`1`, `2`); the ones the
                // generator joins its wires to (`in:0`, `pe`) do not.
                .filter(|pt| *view != "power" || !(pt.name.contains(':') || pt.name == "pe"))
                .map(|pt| ((pt.x - p.0).hypot(pt.y - p.1), view, device, pt))
                .filter(|(d, ..)| *d <= tolerance)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, view, device, pt)| {
            let (owner, terminal) = port_terminal(panel, view, device, &pt.name);
            (owner, terminal, (pt.x, pt.y))
        })
}

/// Where a wire drawn on the power side ends: on a supply line or on a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEnd<'a> {
    Bus,
    Pin(&'a str, &'a str),
}

/// Whether the terminal of a switching device is on its supply side (`1`, `3`, …: `Some(true)`) or
/// on its load side (`2`, `4`, …: `Some(false)`); `None` for anything else.
fn pole_side(panel: &Panel, device: &str, terminal: &str) -> Option<bool> {
    let d = panel.device(device)?;
    // The top pins of a supply line (`L1_in`) are fed, the bus pins below hold other devices.
    if d.kind == crab_core::DeviceKind::Line {
        return Some(terminal.ends_with(crate::nets::LINE_IN));
    }
    if !matches!(
        d.kind,
        crab_core::DeviceKind::Breaker
            | crab_core::DeviceKind::Rcd
            | crab_core::DeviceKind::Fuse
            | crab_core::DeviceKind::Switch
            | crab_core::DeviceKind::Contactor
    ) {
        return None;
    }
    terminal.parse::<u32>().ok().map(|n| n % 2 == 1)
}

/// What a wire drawn from a pole terminal of a switching device means: the supply side of a
/// device to a supply line or to the load side of another device makes it fed from there
/// («Питается от»), and so does a wire from the load side of a device to the supply side of
/// another. Returns the device that is fed and what feeds it (`None`: the supply lines).
pub fn power_feed(
    panel: &Panel,
    from: (&str, &str),
    to: PowerEnd,
) -> Option<(String, Option<String>)> {
    let side = pole_side(panel, from.0, from.1)?;
    match (side, to) {
        (true, PowerEnd::Bus) => Some((from.0.to_owned(), None)),
        (true, PowerEnd::Pin(device, terminal)) => (device != from.0
            && pole_side(panel, device, terminal) == Some(false))
        .then(|| (from.0.to_owned(), Some(device.to_owned()))),
        (false, PowerEnd::Pin(device, terminal)) => (device != from.0
            && pole_side(panel, device, terminal) == Some(true))
        .then(|| (device.to_owned(), Some(from.0.to_owned()))),
        (false, PowerEnd::Bus) => None,
    }
}

/// The places of all the terminals a wire can be drawn from or to on the sheet.
pub fn port_places(sheet: &Sheet) -> Vec<(f32, f32)> {
    sheet
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Symbol { view, ports, .. } if *view == "control" || *view == "board" => {
                Some(ports.iter().map(|pt| (pt.x, pt.y)))
            }
            _ => None,
        })
        .flatten()
        .collect()
}

/// The device and the terminal a port of a symbol is wired as. A part of a device (`K1/coil`,
/// the channel `A1/IO5` of the board) is wired as the device: the ends of a wire are `K1:A1`,
/// `A1:IO5`; a port of a control symbol is named by the terminal of the device.
pub fn port_terminal(panel: &Panel, view: &str, device: &str, port: &str) -> (String, String) {
    let owner = crab_core::split_part(device).0;
    let terminal = match (view, panel.device(owner)) {
        ("control", Some(d)) => terminal_of_port(panel, d, port),
        _ => port.to_owned(),
    };
    (owner.to_owned(), terminal)
}

/// The end of a wire under a point of the page, the nearest one: the wire key, which end it is
/// and where. Which end a point of the wire is comes from the symbol whose port it touches (a
/// signal wire is drawn from the device to the board, though its key starts at the board); a
/// point on no port counts by the drawing order: the first point is the `from` end.
pub fn wire_end_at(
    sheet: &Sheet,
    p: (f32, f32),
    tolerance: f32,
) -> Option<(String, WireEnd, (f32, f32))> {
    // A wire ends a dot (2.5) away from its port: the nearest port within a little more.
    let owner_at = |q: (f32, f32)| {
        sheet
            .items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Symbol { device, ports, .. } => Some((device, ports)),
                _ => None,
            })
            .flat_map(|(device, ports)| {
                ports
                    .iter()
                    .map(move |pt| ((pt.x - q.0).hypot(pt.y - q.1), device))
            })
            .filter(|(d, _)| *d <= 3.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, device)| crab_core::split_part(device).0)
    };
    let mut best: Option<(f32, String, WireEnd, (f32, f32))> = None;
    for item in &sheet.items {
        let ItemKind::Wire { key, from, to } = &item.kind else {
            continue;
        };
        let lines: Vec<&Vec<(f32, f32)>> = item
            .ops
            .iter()
            .filter_map(|&o| match sheet.ops.get(o) {
                Some(Op::Line { points, .. }) => Some(points),
                _ => None,
            })
            .collect();
        let (Some(&first), Some(&last)) = (
            lines.first().and_then(|l| l.first()),
            lines.last().and_then(|l| l.last()),
        ) else {
            continue;
        };
        for (q, by_order) in [(first, WireEnd::From), (last, WireEnd::To)] {
            let d = (q.0 - p.0).hypot(q.1 - p.1);
            if d > tolerance || best.as_ref().is_some_and(|b| b.0 <= d) {
                continue;
            }
            let end = match owner_at(q) {
                Some(owner) if owner == to.device && owner != from.device => WireEnd::To,
                Some(owner) if owner == from.device && owner != to.device => WireEnd::From,
                _ => by_order,
            };
            best = Some((d, key.clone(), end, q));
        }
    }
    best.map(|(_, key, end, q)| (key, end, q))
}

/// The terminal (`DEV:terminal`) of any symbol of the sheet under a point of the page.
pub fn terminal_at(sheet: &Sheet, panel: &Panel, p: (f32, f32), tolerance: f32) -> Option<String> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Symbol {
            view,
            device,
            ports,
            ..
        } = &item.kind
        else {
            return None;
        };
        ports
            .iter()
            .find(|pt| (pt.x - p.0).hypot(pt.y - p.1) <= tolerance)
            .map(|pt| {
                let (owner, terminal) = port_terminal(panel, view, device, &pt.name);
                format!("{owner}:{terminal}")
            })
    })
}

/// Where the end `end` of the wire `key` can be dropped: each terminal of the sheet the panel
/// accepts it on (`DEV:terminal`), with the place to mark. Each is tried on a copy of the project.
pub fn rewire_targets(
    sheet: &Sheet,
    project: &Project,
    lib: &Library,
    key: &str,
    end: WireEnd,
) -> Vec<(String, (f32, f32))> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in &sheet.items {
        let ItemKind::Symbol {
            view,
            device,
            ports,
            ..
        } = &item.kind
        else {
            continue;
        };
        for pt in ports {
            let (owner, terminal) = port_terminal(&project.panel, view, device, &pt.name);
            let target = format!("{owner}:{terminal}");
            if !seen.insert(target.clone()) {
                continue;
            }
            let mut copy = project.clone();
            if crab_core::rewire(&mut copy, lib, key, end, &target).is_ok() {
                out.push((target, (pt.x, pt.y)));
            }
        }
    }
    out
}

/// The wire drawn by hand under a point of the page: its key.
pub fn link_at(sheet: &Sheet, panel: &Panel, p: (f32, f32), tolerance: f32) -> Option<String> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Wire { key, .. } = &item.kind else {
            return None;
        };
        panel.links.iter().find(|l| l.key() == *key)?;
        let near = item.ops.iter().any(|&o| {
            let Some(Op::Line { points, .. }) = sheet.ops.get(o) else {
                return false;
            };
            points.windows(2).any(|w| {
                let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                p.0 >= x0.min(x1) - tolerance
                    && p.0 <= x0.max(x1) + tolerance
                    && p.1 >= y0.min(y1) - tolerance
                    && p.1 <= y0.max(y1) + tolerance
            })
        });
        near.then(|| key.clone())
    })
}

/// The wire (any, drawn by hand or worked out) under a point of the page: its key.
pub fn wire_any_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<String> {
    // The distance from `p` to the segment `a`-`b`.
    let dist = |a: (f32, f32), b: (f32, f32)| {
        let ab = (b.0 - a.0, b.1 - a.1);
        let ap = (p.0 - a.0, p.1 - a.1);
        let len2 = ab.0 * ab.0 + ab.1 * ab.1;
        let t = if len2 > 0.0 {
            ((ap.0 * ab.0 + ap.1 * ab.1) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let rest = (ap.0 - ab.0 * t, ap.1 - ab.1 * t);
        (rest.0 * rest.0 + rest.1 * rest.1).sqrt()
    };
    sheet.items.iter().find_map(|item| {
        let ItemKind::Wire { key, .. } = &item.kind else {
            return None;
        };
        item.ops
            .iter()
            .any(|&o| match sheet.ops.get(o) {
                Some(Op::Line { points, .. }) => {
                    points.windows(2).any(|w| dist(w[0], w[1]) <= tolerance)
                }
                _ => false,
            })
            .then(|| key.clone())
    })
}

/// A point on a segment of a wire: a horizontal segment is a bend (it moves up and down), a vertical
/// segment at an end of the wire is a jog (it moves left and right; a straight wire moves as a whole).
/// The bends and jogs of [`bend_at`] and [`jog_seg_at`] are the same moves at their own handles.
pub fn segment_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<Hit> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Wire { key, .. } = &item.kind else {
            return None;
        };
        let points = item.ops.iter().find_map(|&i| match sheet.ops.get(i)? {
            Op::Line { points, .. } if points.len() >= 2 => Some(points),
            _ => None,
        })?;
        let n = points.len();
        let within = |lo: f32, hi: f32, v: f32| v >= lo - tolerance && v <= hi + tolerance;
        // A jog stands one JOG from its terminal: a route of six or more points with a jog at an end
        // has its horizontal jog as the first segment (start) or as the third from the end (end).
        let jog_start =
            n >= 6 && ((points[1].1 - points[0].1).abs() - crate::route::JOG).abs() < 0.01;
        let jog_end =
            n >= 6 && ((points[n - 1].1 - points[n - 2].1).abs() - crate::route::JOG).abs() < 0.01;
        for i in 0..n - 1 {
            let (a, b) = (points[i], points[i + 1]);
            if (a.1 - b.1).abs() < 0.01
                && (p.1 - a.1).abs() <= tolerance
                && within(a.0.min(b.0), a.0.max(b.0), p.0)
            {
                if (jog_start && i == 1) || (jog_end && i + 3 == n - 1) {
                    return Some(Hit::JogLevel {
                        key: key.clone(),
                        start: jog_start && i == 1,
                        y: a.1,
                    });
                }
                return Some(Hit::Bend {
                    key: key.clone(),
                    y: a.1,
                });
            }
            if (a.0 - b.0).abs() < 0.01
                && (p.0 - a.0).abs() <= tolerance
                && within(a.1.min(b.1), a.1.max(b.1), p.1)
            {
                if n == 2 {
                    return Some(Hit::Jog {
                        key: key.clone(),
                        start: false,
                        both: true,
                        x: a.0,
                    });
                }
                if i == 0 || i + 2 == n {
                    return Some(Hit::Jog {
                        key: key.clone(),
                        start: i == 0,
                        both: false,
                        x: a.0,
                    });
                }
            }
        }
        None
    })
}

/// The supply line whose horizontal part is under a point of the page: its layout key.
pub fn bus_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<String> {
    bus_hit(sheet, p, tolerance).map(|(index, k)| bus_key(index, k))
}

/// The supply line whose horizontal part is under a point of the page: the power sheet (from 0)
/// and the number of the line.
pub fn bus_hit(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<(usize, usize)> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Bus { index, k } = &item.kind else {
            return None;
        };
        let hit = item.ops.iter().any(|&o| {
            let Some(Op::Line { points, .. }) = sheet.ops.get(o) else {
                return false;
            };
            points.windows(2).any(|w| {
                let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                y0 == y1
                    && (p.1 - y0).abs() <= tolerance
                    && p.0 >= x0.min(x1) - tolerance
                    && p.0 <= x0.max(x1) + tolerance
            })
        });
        hit.then_some((*index, *k))
    })
}

/// The part of the rows of a supply line device under a point of the page: the device and the
/// layout key the part moves by (`run:` the riser sideways, `rows:` the rows and `turn:` the turn
/// under the device up and down).
pub fn line_row_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<(String, String)> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::LineRow { device } = &item.kind else {
            return None;
        };
        item.ops.iter().find_map(|&o| {
            let Some(Op::Line { points, .. }) = sheet.ops.get(o) else {
                return None;
            };
            let count = points.len().saturating_sub(1);
            points.windows(2).enumerate().find_map(|(i, w)| {
                let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                let hit = if (x0 - x1).abs() < 0.01 {
                    (p.0 - x0).abs() <= tolerance
                        && p.1 >= y0.min(y1) - tolerance
                        && p.1 <= y0.max(y1) + tolerance
                } else {
                    (p.1 - y0).abs() <= tolerance
                        && p.0 >= x0.min(x1) - tolerance
                        && p.0 <= x0.max(x1) + tolerance
                };
                // A full run: the turn, the riser, the row; a cut one: the row only.
                let key = match (count, i) {
                    (3, 0) => turn_key(device),
                    (3, 1) => run_key(device),
                    _ => rows_key(device),
                };
                hit.then(|| (device.clone(), key))
            })
        })
    })
}

/// The text that can be moved under a point of the page: its layout key.
pub fn label_at(sheet: &Sheet, p: (f32, f32)) -> Option<&str> {
    sheet.items.iter().rev().find_map(|item| {
        let ItemKind::Label { key } = &item.kind else {
            return None;
        };
        item_bounds(sheet, item)
            .is_some_and(|r| r.expand(3.0).contains(p))
            .then_some(key.as_str())
    })
}

/// The rectangle of the text under a point of the page (the same one `label_at` finds).
pub fn label_rect_at(sheet: &Sheet, p: (f32, f32)) -> Option<Bounds> {
    sheet.items.iter().rev().find_map(|item| {
        let ItemKind::Label { .. } = &item.kind else {
            return None;
        };
        item_bounds(sheet, item).filter(|r| r.expand(3.0).contains(p))
    })
}

/// The device and the layout key of a symbol that can be moved by hand (not the board).
pub fn movable(item: &Item) -> Option<(&str, String)> {
    match &item.kind {
        ItemKind::Symbol { view, device, .. } if *view != "board" => {
            Some((device, symbol_key(view, device)))
        }
        _ => None,
    }
}

/// The wire whose middle segment is under a point of the page: its key and the height of the
/// segment. Only a wire routed in three segments has one.
pub fn bend_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<(&str, f32)> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Wire { key, .. } = &item.kind else {
            return None;
        };
        let points = item.ops.iter().find_map(|&i| match sheet.ops.get(i)? {
            Op::Line { points, .. } if matches!(points.len(), 4 | 6 | 8) => Some(points),
            _ => None,
        })?;
        let at = level_index(points);
        let (a, b) = (points[at], points[at + 1]);
        let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
        ((p.1 - a.1).abs() <= tolerance && p.0 >= lo - tolerance && p.0 <= hi + tolerance)
            .then_some((key.as_str(), a.1))
    })
}

/// The vertical segment at an end of a wire under a point of the page: the wire key, whether it
/// is the one at the start of the wire, whether both ends move, and the `x` of the segment. A wire
/// of four points has two; the segments moved sideways make it longer (the jog at the terminal,
/// the segment, the middle one).
pub fn jog_seg_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<(&str, bool, bool, f32)> {
    sheet.items.iter().find_map(|item| {
        let ItemKind::Wire { key, .. } = &item.kind else {
            return None;
        };
        let points = item.ops.iter().find_map(|&i| match sheet.ops.get(i)? {
            Op::Line { points, .. } if matches!(points.len(), 2 | 4 | 6 | 8) => Some(points),
            _ => None,
        })?;
        let n = points.len();
        if n == 2 {
            // A straight vertical wire: pulled sideways it gets a vertical segment of its own at
            // its end.
            let (a, b) = (points[0], points[1]);
            let near = (a.0 - b.0).abs() < 0.01
                && (p.0 - a.0).abs() <= tolerance
                && p.1 >= a.1.min(b.1) - tolerance
                && p.1 <= a.1.max(b.1) + tolerance;
            // Pulled sideways it moves as a whole: both ends get their jog.
            return near.then_some((key.as_str(), false, true, a.0));
        }
        if !matches!(n, 4 | 6 | 8) {
            return None;
        }
        let from_moved = level_index(points) == 3;
        let to_moved = n - 4 - if from_moved { 2 } else { 0 } == 2;
        let start = if from_moved { 2 } else { 0 };
        let end = if to_moved { n - 4 } else { n - 2 };
        let near = |i: usize| {
            let (a, b) = (points[i], points[i + 1]);
            (a.0 - b.0).abs() < 0.01
                && (p.0 - a.0).abs() <= tolerance
                && p.1 >= a.1.min(b.1) - tolerance
                && p.1 <= a.1.max(b.1) + tolerance
        };
        if near(start) {
            Some((key.as_str(), true, false, points[start].0))
        } else if near(end) {
            Some((key.as_str(), false, false, points[end].0))
        } else {
            None
        }
    })
}

/// The vertical segment at an end of a wire under a point of the page: the wire key, whether it is
/// the one at the start of the wire, and whether both ends move. See [`jog_seg_at`].
pub fn jog_at(sheet: &Sheet, p: (f32, f32), tolerance: f32) -> Option<(&str, bool, bool)> {
    jog_seg_at(sheet, p, tolerance).map(|(key, start, both, _)| (key, start, both))
}

/// What a frame on the sheet picks: the devices whose symbols touch it and the wires with a point
/// in it (keys).
pub fn group_in(sheet: &Sheet, frame: Bounds) -> (Vec<String>, Vec<String>) {
    let mut devices: Vec<String> = Vec::new();
    let mut wires: Vec<String> = Vec::new();
    for item in &sheet.items {
        match &item.kind {
            ItemKind::Symbol { device, .. } => {
                if item_bounds(sheet, item).is_some_and(|r| r.intersects(&frame)) {
                    let owner = crab_core::split_part(device).0.to_owned();
                    if !devices.contains(&owner) {
                        devices.push(owner);
                    }
                }
            }
            ItemKind::Wire { key, .. } => {
                let inside = item.ops.iter().any(|&o| match sheet.ops.get(o) {
                    Some(Op::Line { points, .. }) => points.iter().any(|&p| frame.contains(p)),
                    _ => false,
                });
                if inside && !wires.contains(key) {
                    wires.push(key.clone());
                }
            }
            _ => {}
        }
    }
    (devices, wires)
}

/// The view of a symbol item (`power`, `control`, `board`); empty for anything else.
fn symbol_view(item: &Item) -> &'static str {
    match &item.kind {
        ItemKind::Symbol { view, .. } => view,
        _ => "",
    }
}

/// What a press on a sheet grabs when it starts a drag, checked in the order of the egui editor:
/// a free text, the end of a wire (with Ctrl), a terminal, a bend, a jog,
/// the rows of a supply line, a supply line, a symbol. With Shift only a free text. `None`:
/// nothing to drag, or the symbol under the point is not movable (the board). `panel` is `None`
/// when the project is not open: no terminal is grabbed then.
///
/// The tolerance is in the units of the page; a terminal is grabbed from [`GRAB`] times as far,
/// a wire end from 1.5 times.
pub fn grab_at(
    sheet: &Sheet,
    panel: Option<&Panel>,
    p: (f32, f32),
    tolerance: f32,
    mods: Mods,
) -> Option<Hit> {
    // With Shift held only a free text is taken: nothing else on the sheet is grabbed or moved.
    if mods.shift {
        // Only free texts count: a designation lying over a text must not hide it.
        return sheet
            .items
            .iter()
            .rev()
            .find_map(|item| {
                let ItemKind::Label { key } = &item.kind else {
                    return None;
                };
                let id = text_id(key)?;
                item_bounds(sheet, item)
                    .is_some_and(|r| r.expand(3.0).contains(p))
                    .then_some(id)
            })
            .map(|id| Hit::Text { id });
    }
    if let Some(id) = label_at(sheet, p).and_then(text_id) {
        return Some(Hit::Text { id });
    }
    if mods.ctrl {
        if let Some((key, end, (x, y))) = wire_end_at(sheet, p, tolerance * 1.5) {
            return Some(Hit::WireEnd { key, end, x, y });
        }
    }
    if let Some((device, port, (x, y))) =
        panel.and_then(|panel| port_at(sheet, panel, p, tolerance * GRAB))
    {
        return Some(Hit::Port { device, port, x, y });
    }
    if let Some((key, y)) = bend_at(sheet, p, tolerance) {
        return Some(Hit::Bend {
            key: key.to_owned(),
            y,
        });
    }
    if let Some((key, start, both, x)) = jog_seg_at(sheet, p, tolerance) {
        return Some(Hit::Jog {
            key: key.to_owned(),
            start,
            both,
            x,
        });
    }
    if let Some((device, key)) = line_row_at(sheet, p, tolerance) {
        return Some(Hit::LineRow { device, key });
    }
    if let Some((index, k)) = bus_hit(sheet, p, tolerance) {
        return Some(Hit::Bus {
            index,
            k,
            key: bus_key(index, k),
        });
    }
    let item = symbol_at(sheet, p)?;
    let (device, key) = movable(item)?;
    Some(Hit::Symbol {
        device: device.to_owned(),
        view: symbol_view(item),
        key,
    })
}

/// The id of a free text by its layout key.
fn text_id(key: &str) -> Option<u32> {
    crab_core::text_of_key(key)
}

/// What a press on the sheet `index` of the document grabs, as the web editor takes it: a press
/// with Shift held and no Ctrl. A reference comes first (a click on it opens its sheet), then the
/// drag targets of [`grab_at`], then the end of a supply line, then a wire. `None`: empty paper.
pub fn hit_at(
    doc: &Document,
    index: usize,
    panel: &Panel,
    x: f32,
    y: f32,
    tol: f32,
    shift: bool,
) -> Option<Hit> {
    let sheet = doc.sheets.get(index)?;
    let p = (x, y);
    // With Shift only a text answers, so a reference does not take the press.
    if let Some((target, zone)) = ref_at(sheet, p).filter(|_| !shift) {
        return Some(Hit::Ref {
            sheet: target.map_or(index, |n| n.saturating_sub(1)),
            zone,
        });
    }
    let mods = Mods { shift, ctrl: false };
    if let Some(hit) = grab_at(sheet, Some(panel), p, tol, mods) {
        return Some(hit);
    }
    // With Shift held nothing but a text answers the press: no wire or supply line is picked.
    if shift {
        return None;
    }
    if let Some((index, k, to)) = bus_end_at(sheet, p, doc.page_size().0) {
        return Some(Hit::BusEnd { index, k, to });
    }
    if let Some(hit) = segment_at(sheet, p, tol) {
        return Some(hit);
    }
    wire_any_at(sheet, p, tol).map(|key| Hit::Wire { key })
}
