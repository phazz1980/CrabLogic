//! The box of a module made from an element of the user (`specs/panel-elements`, task 4): a
//! frame with the designation, the groups of terminals on the sides the user chose, the caption of
//! every group inside the frame, the names of the terminals outside of it.

use crab_core::panel_element::{ElementDef, GroupKind, Side, SvgAt};
use crab_core::{Device, DeviceKind, Panel};

use crate::canvas::{Align, Canvas, DOT, INK, TEXT, TEXT_S, THIN, WEAK};
use crate::control::Pins;
use crate::nets::Nets;
use crate::scene::{Dir, ItemKind, Port};

/// Distance between two terminals of a side.
const STEP: f32 = 20.0;
/// Room between the corner of the box and the first terminal of a side.
const PAD: f32 = 15.0;
/// Room between two groups of one side, besides the step.
const GROUP_GAP: f32 = 10.0;
/// The smallest box.
const MIN_W: f32 = 90.0;
const MIN_H: f32 = 60.0;
/// The room a drawing inside the box has at least, in both directions.
const DRAWING_MIN: f32 = 50.0;
/// Width of a character of a caption (about half its size).
const CHAR_W: f32 = 0.5 * TEXT_S;

/// A terminal of the box: its name, its place from the top left corner and the way a wire leaves.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxTerminal {
    pub name: String,
    pub at: (f32, f32),
    pub dir: Dir,
}

/// A caption of a group of terminals: its text, the place of its first terminal and the length the
/// group covers along its side.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxCaption {
    pub text: String,
    pub side: Side,
    pub from: f32,
    pub len: f32,
}

/// The box of an element: its size and what stands on it.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxLayout {
    pub w: f32,
    pub h: f32,
    pub terminals: Vec<BoxTerminal>,
    pub captions: Vec<BoxCaption>,
}

/// Works out the box of `element`: the groups stand on their sides in the order they are written.
pub fn box_layout(element: &ElementDef) -> BoxLayout {
    if !element.grid.is_empty() {
        return grid_layout(element);
    }
    // The length every side takes and the offsets of its groups.
    let mut used = [PAD; 4];
    let slot = |side: Side| match side {
        Side::Top => 0,
        Side::Bottom => 1,
        Side::Left => 2,
        Side::Right => 3,
    };
    let mut placed: Vec<(Side, f32, &str, &[String])> = Vec::new();
    for group in &element.groups {
        let at = &mut used[slot(group.side)];
        placed.push((group.side, *at, &group.caption, &group.terminals));
        *at += group.terminals.len() as f32 * STEP + GROUP_GAP;
    }
    let side_len = |side: Side| used[slot(side)] - GROUP_GAP + PAD - STEP / 2.0;
    let caption_w = |side: Side| {
        placed
            .iter()
            .filter(|(s, ..)| *s == side)
            .map(|(_, _, caption, _)| caption.chars().count() as f32 * CHAR_W)
            .fold(0.0, f32::max)
    };
    // With a drawing inside, the box leaves it room between the captions of its sides.
    let drawing = !element.svg.is_empty();
    let w = MIN_W
        .max(side_len(Side::Top))
        .max(side_len(Side::Bottom))
        .max(caption_w(Side::Left) + caption_w(Side::Right) + 40.0)
        .max(if drawing {
            caption_w(Side::Left) + caption_w(Side::Right) + 16.0 + 16.0 + DRAWING_MIN
        } else {
            0.0
        });
    let h = MIN_H
        .max(side_len(Side::Left))
        .max(side_len(Side::Right))
        .max(if drawing {
            24.0 + 18.0 + DRAWING_MIN
        } else {
            0.0
        });
    let mut terminals = Vec::new();
    let mut captions = Vec::new();
    for (side, from, caption, names) in placed {
        for (i, name) in names.iter().enumerate() {
            let along = from + i as f32 * STEP;
            let (at, dir) = match side {
                Side::Top => ((along, 0.0), Dir::Up),
                Side::Bottom => ((along, h), Dir::Down),
                Side::Left => ((0.0, along), Dir::Left),
                Side::Right => ((w, along), Dir::Right),
            };
            terminals.push(BoxTerminal {
                name: name.clone(),
                at,
                dir,
            });
        }
        if !caption.is_empty() {
            captions.push(BoxCaption {
                text: caption.to_owned(),
                side,
                from,
                len: (names.len().max(1) - 1) as f32 * STEP,
            });
        }
    }
    BoxLayout {
        w,
        h,
        terminals,
        captions,
    }
}

/// The box of an element with a grid: the size and the places of the terminals are the user's.
fn grid_layout(element: &ElementDef) -> BoxLayout {
    let (w, h) = (
        f32::from(element.grid.cols) * STEP,
        f32::from(element.grid.rows) * STEP,
    );
    let mut terminals = Vec::new();
    let mut captions = Vec::new();
    for (group, cells) in element.groups.iter().zip(&element.grid.cells) {
        for (name, &cell) in group.terminals.iter().zip(cells) {
            let along = (f32::from(cell) + 0.5) * STEP;
            let (at, dir) = match group.side {
                Side::Top => ((along, 0.0), Dir::Up),
                Side::Bottom => ((along, h), Dir::Down),
                Side::Left => ((0.0, along), Dir::Left),
                Side::Right => ((w, along), Dir::Right),
            };
            terminals.push(BoxTerminal {
                name: name.clone(),
                at,
                dir,
            });
        }
        if let (false, Some(&first), Some(&last)) =
            (group.caption.is_empty(), cells.first(), cells.last())
        {
            captions.push(BoxCaption {
                text: group.caption.clone(),
                side: group.side,
                from: (f32::from(first) + 0.5) * STEP,
                len: f32::from(last - first) * STEP,
            });
        }
    }
    BoxLayout {
        w,
        h,
        terminals,
        captions,
    }
}

/// The kinds of device a module can be fed from: those with output terminals.
pub fn can_feed_module(panel: &Panel, source: &Device) -> bool {
    matches!(
        source.kind,
        DeviceKind::Breaker
            | DeviceKind::Rcd
            | DeviceKind::Fuse
            | DeviceKind::Switch
            | DeviceKind::Contactor
            | DeviceKind::Relay
            | DeviceKind::Line
    ) || (source.kind == DeviceKind::Aux && panel.device(&source.of).is_some())
}

/// The terminals of `source` a conductor leaves it by, in the order of the conductors: the even
/// poles of a switching device (`2`, `4`…), the second terminal of a contact.
fn outputs_of(panel: &Panel, source: &Device) -> Vec<String> {
    if source.kind == DeviceKind::Aux {
        return vec![crate::nets::aux_terminals(panel, source).1];
    }
    if source.kind == DeviceKind::Line {
        // A supply line gives its conductors by their names, the load side of each.
        return crate::nets::terminals_of(panel, source)
            .into_iter()
            .filter(|t| !t.ends_with(crate::nets::LINE_IN))
            .collect();
    }
    crate::nets::terminals_of(panel, source)
        .into_iter()
        .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
        .skip(1)
        .step_by(2)
        .collect()
}

/// The terminals of the supply of `module` (those of the groups of the kind `power`).
fn power_pins(panel: &Panel, module: &Device) -> Vec<String> {
    panel
        .element(&module.element)
        .map(|e| {
            e.groups
                .iter()
                .filter(|g| g.kind == GroupKind::Power)
                .flat_map(|g| g.terminals.iter().cloned())
                .collect()
        })
        .unwrap_or_default()
}

/// Feeds the module `module` from the device `source` (`None`: takes the supply away): the
/// supply terminals of the module are wired, in order, to the outputs of the source, and the
/// conductors the source does not give (the neutral) to the buses of the panel. The wires are
/// hand wires (`links`); the old ones of those terminals are replaced.
pub fn feed_module(panel: &mut Panel, module: &str, source: Option<&str>) -> Result<(), String> {
    let device = panel
        .device(module)
        .filter(|d| d.kind == DeviceKind::Module)
        .ok_or_else(|| format!("«{module}»: нет такого модуля"))?;
    let pins = power_pins(panel, device);
    if pins.is_empty() {
        return Err(format!("у модуля «{module}» нет выводов питания"));
    }
    let outputs = match source {
        // Straight to the supply lines of the panel.
        Some(id) if id == crate::nets::BUS => Vec::new(),
        Some(id) => {
            let source = panel
                .device(id)
                .filter(|d| can_feed_module(panel, d))
                .ok_or_else(|| format!("«{id}»: от этого устройства модуль не питается"))?;
            outputs_of(panel, source)
        }
        None => Vec::new(),
    };
    let ends: Vec<String> = pins.iter().map(|p| format!("{module}:{p}")).collect();
    panel
        .links
        .retain(|l| !ends.contains(&l.from) && !ends.contains(&l.to));
    let Some(source) = source else {
        return Ok(());
    };
    let lines: Vec<&str> = crate::nets::mains(panel.supply)
        .iter()
        .copied()
        .filter(|l| *l != "PE")
        .collect();
    // The pins pair with the sources by the name of the conductor (`L1`, `N`); the earth pin is
    // wired by the earth wires of the nets, not here. A name that is no conductor goes by order.
    let mut k = 0;
    for end in &ends {
        let pin = end.split_once(':').map_or("", |(_, p)| p);
        if pin == "PE" {
            continue;
        }
        let i = lines.iter().position(|l| *l == pin).unwrap_or(k);
        k += 1;
        let to = match (outputs.get(i), lines.get(i)) {
            (Some(out), _) => format!("{source}:{out}"),
            (None, Some(line)) => format!("bus:{line}"),
            (None, None) => continue,
        };
        panel.links.push(crab_core::WireLink {
            from: end.clone(),
            to,
        });
    }
    Ok(())
}

/// The device `module` is fed from (see [`feed_module`]), if a supply terminal of it is wired to
/// one; `bus` when its supply terminals go straight to the supply lines.
pub fn module_feeder(panel: &Panel, module: &str) -> Option<String> {
    let device = panel.device(module)?;
    let pins = power_pins(panel, device);
    let device_feeder = panel.links.iter().find_map(|l| {
        let (own, other) = pins
            .iter()
            .map(|p| format!("{module}:{p}"))
            .find_map(|end| {
                if l.from == end {
                    Some((end, &l.to))
                } else if l.to == end {
                    Some((end, &l.from))
                } else {
                    None
                }
            })?;
        let _ = own;
        crab_core::link_bus(other).is_none().then(|| {
            other
                .split_once(':')
                .map_or(other.clone(), |(d, _)| d.to_owned())
        })
    });
    device_feeder.or_else(|| {
        let wired = panel.links.iter().any(|l| {
            pins.iter().any(|p| {
                let end = format!("{module}:{p}");
                (l.from == end && crab_core::link_bus(&l.to).is_some())
                    || (l.to == end && crab_core::link_bus(&l.from).is_some())
            })
        });
        wired.then(|| crate::nets::BUS.to_owned())
    })
}

/// Draws the module `device` with its top left corner at `(x, y)`; the terminals are noted in
/// `pins`. A module whose element is missing is a plain box with its designation (the check of the
/// panel tells about it).
pub(crate) fn draw_module(
    c: &mut Canvas,
    panel: &Panel,
    nets: &Nets,
    device: &Device,
    (x, y): (f32, f32),
    pins: &mut Pins,
    with_outputs: bool,
) {
    let element = panel.element(&device.element);
    let layout = element.map_or(
        BoxLayout {
            w: MIN_W,
            h: MIN_H,
            terminals: Vec::new(),
            captions: Vec::new(),
        },
        box_layout,
    );
    let (w, h) = (layout.w, layout.h);
    // The drawing of the element, read from its SVG; a file that cannot be read gives no drawing.
    let drawing = element
        .filter(|e| !e.svg.is_empty())
        .and_then(|e| crate::svg::parse(&e.svg).ok());
    let item = c.begin(ItemKind::Symbol {
        view: "control",
        device: device.id.clone(),
        origin: (x, y),
        ports: Vec::new(),
    });
    if !element.is_some_and(|e| e.grid.frameless) {
        c.rect(x, y, w, h, THIN, INK);
    }
    if let Some(drawing) = &drawing {
        // The designation stands outside, at the top left corner: the middle is the drawing's.
        c.bold(
            x - 8.0,
            y - 8.0,
            &device.designation(),
            TEXT,
            Align::Right,
            INK,
        );
        draw_svg(
            c,
            drawing,
            &layout,
            (x, y),
            element.and_then(|e| e.grid.svg_at),
        );
    } else {
        c.bold(
            x + w / 2.0,
            y + h / 2.0 + 5.0,
            &device.designation(),
            TEXT,
            Align::Center,
            INK,
        );
    }
    // The captions of the groups stand inside the frame, along their sides.
    // The names of the terminals are inside too, so a caption stands past them.
    let names_w = |dir: Dir| {
        layout
            .terminals
            .iter()
            .filter(|t| t.dir == dir)
            .map(|t| t.name.chars().count() as f32 * CHAR_W + 10.0)
            .fold(0.0, f32::max)
    };
    for caption in &layout.captions {
        let middle = caption.from + caption.len / 2.0;
        let (px, py, align) = match caption.side {
            Side::Top => (x + middle, y + 32.0, Align::Center),
            Side::Bottom => (x + middle, y + h - 22.0, Align::Center),
            Side::Left => (x + 6.0 + names_w(Dir::Left), y + middle + 4.0, Align::Left),
            Side::Right => (
                x + w - 6.0 - names_w(Dir::Right),
                y + middle + 4.0,
                Align::Right,
            ),
        };
        c.text(px, py, &caption.text, TEXT_S, align, WEAK);
    }
    // The name of the element, the rating and the data fields stand under the box.
    let mut lines: Vec<String> = Vec::new();
    if let Some(element) = element {
        lines.push(element.name.clone());
        for field in &element.fields {
            if let Some(value) = device.data.get(&field.name).filter(|v| !v.is_empty()) {
                let caption = if field.caption.is_empty() {
                    &field.name
                } else {
                    &field.caption
                };
                lines.push(format!("{caption}: {value}"));
            }
        }
    }
    if !device.rating.is_empty() {
        lines.push(device.rating.clone());
    }
    for (i, line) in lines.iter().enumerate() {
        c.text(
            x + w / 2.0,
            y + h + 28.0 + i as f32 * 12.0,
            line,
            TEXT_S,
            Align::Center,
            WEAK,
        );
    }
    c.end();
    if let Some(element) = element.filter(|_| with_outputs) {
        draw_outputs(c, nets, device, element, (x + w + OUTPUTS_DX, y));
    }
    for t in &layout.terminals {
        let (px, py) = (x + t.at.0, y + t.at.1);
        c.circle(px, py, DOT, THIN, INK);
        // The names of the terminals stand outside the frame, by their terminals.
        let (tx, ty, align) = match t.dir {
            Dir::Up => (px + 5.0, py - 6.0, Align::Left),
            Dir::Down => (px + 5.0, py + 14.0, Align::Left),
            Dir::Left => (px - 7.0, py + 4.0, Align::Right),
            Dir::Right => (px + 7.0, py + 4.0, Align::Left),
        };
        // A terminal without a name has no text.
        if !crab_core::panel_grid::is_unnamed(&t.name) {
            c.text(tx, ty, &t.name, TEXT_S, align, INK);
        }
        c.port(
            item,
            Port {
                name: t.name.clone(),
                x: px,
                y: py,
                dir: t.dir,
            },
        );
        pins.insert((device.id.clone(), t.name.clone()), ((px, py), t.dir));
    }
}

/// The drawing (SVG) of `element` alone, as the box draws it (its top left corner at `(0, 0)`, a
/// cell is [`CELL_PX`]): what the editor of elements shows over its grid. Empty without a drawing.
pub fn drawing_ops(element: &ElementDef) -> Vec<crate::Op> {
    let Some(drawing) = (!element.svg.is_empty())
        .then(|| crate::svg::parse(&element.svg).ok())
        .flatten()
    else {
        return Vec::new();
    };
    let mut c = Canvas::new();
    draw_svg(
        &mut c,
        &drawing,
        &box_layout(element),
        (0.0, 0.0),
        element.grid.svg_at,
    );
    c.into_parts().1
}

/// Size of a cell of the grid of a box, in the units of the sheet.
pub const CELL_PX: f32 = STEP;

/// Draws `drawing` inside the frame of the box at `(x, y)`: fitted with its proportions into the
/// room the captions of the groups leave, in the colour of the sheet.
fn draw_svg(
    c: &mut Canvas,
    drawing: &crate::svg::Drawing,
    layout: &BoxLayout,
    (x, y): (f32, f32),
    placed: Option<SvgAt>,
) {
    use crate::svg::Shape;
    // A drawing the user placed stands in its rectangle, turned as asked.
    let turned;
    let drawing = match placed {
        Some(at) if at.angle != 0.0 => {
            turned = drawing.rotated(at.angle);
            &turned
        }
        _ => drawing,
    };
    let Some(((x0, y0), (x1, y1))) = drawing.bounds() else {
        return;
    };
    let caption_w = |side: Side| {
        layout
            .captions
            .iter()
            .filter(|c| c.side == side)
            .map(|c| c.text.chars().count() as f32 * CHAR_W + 8.0)
            .fold(0.0, f32::max)
    };
    let has = |side: Side| layout.captions.iter().any(|c| c.side == side);
    let (left, right, top, bottom) = match placed {
        Some(at) => (
            x + at.x * STEP,
            x + (at.x + at.w) * STEP,
            y + at.y * STEP,
            y + (at.y + at.h) * STEP,
        ),
        None => (
            x + 8.0 + caption_w(Side::Left),
            x + layout.w - 8.0 - caption_w(Side::Right),
            y + if has(Side::Top) { 40.0 } else { 10.0 },
            y + layout.h - if has(Side::Bottom) { 34.0 } else { 10.0 },
        ),
    };
    let (room_w, room_h) = (right - left, bottom - top);
    if room_w < 8.0 || room_h < 8.0 {
        return;
    }
    let (dw, dh) = ((x1 - x0).max(1e-3), (y1 - y0).max(1e-3));
    let scale = (room_w / dw).min(room_h / dh);
    let origin = (
        left + (room_w - dw * scale) / 2.0 - x0 * scale,
        top + (room_h - dh * scale) / 2.0 - y0 * scale,
    );
    let at = |(px, py): (f32, f32)| (origin.0 + px * scale, origin.1 + py * scale);
    for shape in &drawing.shapes {
        match shape {
            Shape::Line(points) => {
                let points: Vec<(f32, f32)> = points.iter().map(|&p| at(p)).collect();
                c.line(&points, THIN, INK);
            }
            Shape::Rect { x, y, w, h } => {
                let (rx, ry) = at((*x, *y));
                c.rect(rx, ry, w * scale, h * scale, THIN, INK);
            }
            Shape::Circle { x, y, r } => {
                let (cx, cy) = at((*x, *y));
                c.circle(cx, cy, r * scale, THIN, INK);
            }
            Shape::Text {
                x,
                y,
                text,
                size,
                align,
            } => {
                let size = (size * scale).clamp(5.0, 14.0);
                let (tx, ty) = at((*x, *y));
                c.text(tx, ty - size * 0.35, text, size, *align, INK);
            }
        }
    }
}

/// The list of the outputs stands this far right of the box (room for the names of the terminals
/// on its right side).
const OUTPUTS_DX: f32 = 80.0;
/// Pitch of the rows of the list of the outputs.
const ROW_H: f32 = 12.0;

/// The rows of the list of the outputs of a module: each terminal of a group of outputs and where
/// its wires go (`-M1:L`, with the number of the wire), or a dash for a terminal that is free.
pub fn output_rows(nets: &Nets, device: &Device, element: &ElementDef) -> Vec<(String, String)> {
    element
        .groups
        .iter()
        .filter(|g| g.kind == GroupKind::Outputs)
        .flat_map(|g| g.terminals.iter())
        .map(|terminal| {
            let me = format!("{}:{terminal}", device.id);
            let to: Vec<String> = nets
                .wires
                .iter()
                .filter_map(|w| {
                    let other = if w.from.to_string() == me {
                        &w.to
                    } else if w.to.to_string() == me {
                        &w.from
                    } else {
                        return None;
                    };
                    Some(format!("-{other} ({})", w.number))
                })
                .collect();
            let to = if to.is_empty() {
                "—".to_owned()
            } else {
                to.join(", ")
            };
            (terminal.clone(), to)
        })
        .collect()
}

/// Draws the list of the outputs beside the box: the caption, then a row for each terminal.
fn draw_outputs(
    c: &mut Canvas,
    nets: &Nets,
    device: &Device,
    element: &ElementDef,
    (x, y): (f32, f32),
) {
    let rows = output_rows(nets, device, element);
    if rows.is_empty() {
        return;
    }
    c.bold(x, y + 10.0, "Выходы", TEXT_S, Align::Left, INK);
    for (i, (terminal, to)) in rows.iter().enumerate() {
        let ry = y + 24.0 + i as f32 * ROW_H;
        c.text(x, ry, terminal, TEXT_S, Align::Left, INK);
        c.text(x + 30.0, ry, to, TEXT_S, Align::Left, WEAK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_core::panel_element::{GroupKind, TerminalGroup};

    fn thermo() -> ElementDef {
        ElementDef {
            id: "thermo2".into(),
            name: "Терморегулятор".into(),
            prefix: "A".into(),
            group: String::new(),
            svg: String::new(),
            grid: Default::default(),
            power_phases: None,
            fields: Vec::new(),
            groups: vec![
                TerminalGroup {
                    caption: "Питание".into(),
                    kind: GroupKind::Power,
                    side: Side::Top,
                    terminals: vec!["L".into(), "N".into()],
                },
                TerminalGroup::numbered("Датчики", GroupKind::Inputs, Side::Left, 1, 4),
                TerminalGroup {
                    caption: "RS-485".into(),
                    kind: GroupKind::Bus,
                    side: Side::Bottom,
                    terminals: vec!["A".into(), "B".into(), "GND".into()],
                },
                TerminalGroup::numbered("Выходы", GroupKind::Outputs, Side::Right, 5, 3),
            ],
        }
    }

    fn at(layout: &BoxLayout, name: &str) -> (f32, f32) {
        layout.terminals.iter().find(|t| t.name == name).unwrap().at
    }

    #[test]
    fn the_groups_stand_on_the_sides_the_user_chose() {
        let layout = box_layout(&thermo());
        // Top terminals lie on the top edge, left ones on the left edge, and so on.
        assert_eq!(at(&layout, "L").1, 0.0);
        assert_eq!(at(&layout, "1").0, 0.0);
        assert_eq!(at(&layout, "A").1, layout.h);
        assert_eq!(at(&layout, "5").0, layout.w);
        // The order of a side is the order of its terminals, a step apart.
        assert_eq!(at(&layout, "N").0 - at(&layout, "L").0, STEP);
        assert_eq!(at(&layout, "2").1 - at(&layout, "1").1, STEP);
        assert_eq!(layout.captions.len(), 4);
    }

    #[test]
    fn the_box_holds_the_longest_side() {
        let layout = box_layout(&thermo());
        assert!(layout.h >= at(&layout, "4").1 + PAD);
        assert!(layout.w >= at(&layout, "GND").0 + PAD);
        let tiny = ElementDef {
            groups: vec![TerminalGroup::numbered(
                "",
                GroupKind::Plain,
                Side::Top,
                1,
                1,
            )],
            ..thermo()
        };
        let layout = box_layout(&tiny);
        assert_eq!((layout.w, layout.h), (MIN_W, MIN_H));
    }

    #[test]
    fn two_groups_of_one_side_keep_a_gap() {
        let element = ElementDef {
            groups: vec![
                TerminalGroup::numbered("", GroupKind::Plain, Side::Top, 1, 2),
                TerminalGroup::numbered("", GroupKind::Plain, Side::Top, 3, 2),
            ],
            ..thermo()
        };
        let layout = box_layout(&element);
        assert_eq!(at(&layout, "3").0 - at(&layout, "2").0, STEP + GROUP_GAP);
    }

    #[test]
    fn drawing_notes_every_terminal_in_pins() {
        let panel: Panel =
            toml::from_str("[[device]]\nid = \"A1\"\nkind = \"module\"\nelement = \"thermo2\"\n")
                .unwrap();
        let mut panel = panel;
        panel.elements.push(thermo());
        let mut canvas = Canvas::new();
        let mut pins = Pins::new();
        draw_module(
            &mut canvas,
            &panel,
            &Nets::default(),
            panel.device("A1").unwrap(),
            (100.0, 200.0),
            &mut pins,
            true,
        );
        assert_eq!(pins.len(), 12);
        let ((x, y), dir) = pins[&("A1".to_owned(), "L".to_owned())];
        assert_eq!((x, y, dir), (115.0, 200.0, Dir::Up));
        let ((x, _), dir) = pins[&("A1".to_owned(), "5".to_owned())];
        assert_eq!(dir, Dir::Right);
        assert!(x > 100.0);
    }

    #[test]
    fn the_list_of_outputs_names_where_each_terminal_goes() {
        use crate::nets::{Pin, Wire, WireClass};
        let panel: Panel = toml::from_str(
            "[[device]]
id = \"A1\"
kind = \"module\"
element = \"thermo2\"
",
        )
        .unwrap();
        let element = thermo();
        let nets = Nets {
            wires: vec![Wire {
                number: 7,
                net: 0,
                class: WireClass::Power,
                from: Pin::new("A1", "5"),
                to: Pin::new("M1", "L"),
            }],
            ..Nets::default()
        };
        let rows = output_rows(&nets, panel.device("A1").unwrap(), &element);
        assert_eq!(
            rows,
            [
                ("5".to_owned(), "-M1:L (7)".to_owned()),
                ("6".to_owned(), "—".to_owned()),
                ("7".to_owned(), "—".to_owned()),
            ]
        );
    }

    fn draw_ops(element: ElementDef) -> (Vec<crate::Op>, BoxLayout) {
        let layout = box_layout(&element);
        let mut panel: Panel = toml::from_str(
            "[[device]]
id = \"A1\"
kind = \"module\"
element = \"thermo2\"
",
        )
        .unwrap();
        panel.elements.push(element);
        let mut canvas = Canvas::new();
        draw_module(
            &mut canvas,
            &panel,
            &Nets::default(),
            panel.device("A1").unwrap(),
            (100.0, 200.0),
            &mut Pins::new(),
            true,
        );
        (canvas.into_parts().1, layout)
    }

    #[test]
    fn a_grid_puts_the_terminals_in_the_cells_the_user_chose() {
        use crab_core::panel_grid::{apply, GridPin};
        let mut def = ElementDef {
            id: "g".into(),
            name: "G".into(),
            prefix: "A".into(),
            ..Default::default()
        };
        let pin = |side, cell, name: &str| GridPin {
            side,
            cell,
            kind: GroupKind::Plain,
            name: name.into(),
            caption: String::new(),
        };
        apply(
            &mut def,
            6,
            4,
            &[pin(Side::Top, 1, "1"), pin(Side::Right, 3, "2")],
        );
        let layout = box_layout(&def);
        assert_eq!((layout.w, layout.h), (6.0 * STEP, 4.0 * STEP));
        assert_eq!(layout.terminals[0].at, (1.5 * STEP, 0.0));
        assert_eq!(layout.terminals[1].at, (6.0 * STEP, 3.5 * STEP));
    }

    #[test]
    fn the_svg_is_drawn_inside_the_frame_and_the_designation_moves_out() {
        use crate::canvas::Op;
        let mut element = thermo();
        element.svg = r#"<svg viewBox="0 0 40 20"><circle cx="20" cy="10" r="8"/><line x1="0" y1="10" x2="40" y2="10"/></svg>"#.to_owned();
        let (ops, layout) = draw_ops(element);
        // The circle of the drawing lies inside the box.
        let circle = ops
            .iter()
            .find_map(|op| match op {
                Op::Circle { x, y, r, .. } if *r > 3.0 => Some((*x, *y, *r)),
                _ => None,
            })
            .expect("the circle of the drawing");
        assert!(circle.0 - circle.2 > 100.0 && circle.0 + circle.2 < 100.0 + layout.w);
        assert!(circle.1 - circle.2 > 200.0 && circle.1 + circle.2 < 200.0 + layout.h);
        // The designation is left of and above the box, not in the middle.
        let name = ops
            .iter()
            .find_map(|op| match op {
                Op::Text { text, x, y, .. } if text == "-A1" => Some((*x, *y)),
                _ => None,
            })
            .unwrap();
        assert!(name.0 < 100.0 && name.1 < 200.0, "{name:?}");
    }

    #[test]
    fn a_placed_drawing_stands_in_its_rectangle_turned_and_the_frame_can_go() {
        use crate::canvas::Op;
        use crab_core::panel_element::SvgAt;
        use crab_core::panel_grid::{apply, GridPin};
        let mut element = ElementDef {
            id: "thermo2".into(),
            name: "G".into(),
            prefix: "A".into(),
            svg: r#"<svg viewBox="0 0 40 20"><line x1="0" y1="10" x2="40" y2="10"/></svg>"#
                .to_owned(),
            ..Default::default()
        };
        let pin = GridPin {
            side: Side::Top,
            cell: 0,
            kind: GroupKind::Plain,
            name: "1".into(),
            caption: String::new(),
        };
        apply(&mut element, 8, 6, &[pin]);
        element.grid.svg_at = Some(SvgAt {
            x: 2.0,
            y: 1.0,
            w: 4.0,
            h: 2.0,
            angle: 0.0,
        });
        let line_of = |ops: Vec<Op>| {
            ops.into_iter().find_map(|op| match op {
                Op::Line { points, .. } if points.len() == 2 && points[0].1 == points[1].1 => {
                    Some(points)
                }
                _ => None,
            })
        };
        // The line of the drawing fills the width of its rectangle: cells 2 to 6.
        let flat = line_of(drawing_ops(&element)).expect("the line");
        assert_eq!((flat[0].0, flat[1].0), (2.0 * STEP, 6.0 * STEP));
        // Turned a quarter, it stands upright and is fitted into the height of the rectangle.
        element.grid.svg_at.as_mut().unwrap().angle = 90.0;
        let ops = drawing_ops(&element);
        let upright = ops
            .into_iter()
            .find_map(|op| match op {
                Op::Line { points, .. } if (points[0].0 - points[1].0).abs() < 0.01 => Some(points),
                _ => None,
            })
            .expect("an upright line");
        assert!((upright[0].1 - upright[1].1).abs() > 1.0);
        // The frame goes when asked; the pins and the drawing stay.
        let (with, _) = draw_ops(element.clone());
        assert!(with.iter().any(|op| matches!(op, Op::Rect { .. })));
        element.grid.frameless = true;
        let (without, layout) = draw_ops(element);
        assert!(!without.iter().any(|op| matches!(op, Op::Rect { .. })));
        assert!(without.iter().any(|op| matches!(op, Op::Circle { .. })));
        assert_eq!(layout.terminals.len(), 1);
    }

    #[test]
    fn a_broken_svg_leaves_the_plain_box() {
        use crate::canvas::Op;
        let mut element = thermo();
        element.svg = "это не SVG".to_owned();
        let (ops, layout) = draw_ops(element);
        let name = ops
            .iter()
            .find_map(|op| match op {
                Op::Text { text, x, y, .. } if text == "-A1" => Some((*x, *y)),
                _ => None,
            })
            .unwrap();
        // In the middle of the box, as without a drawing.
        assert_eq!(name.0, 100.0 + layout.w / 2.0);
        assert!(name.1 > 200.0);
    }
}
