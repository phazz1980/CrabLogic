//! Sheet preview, and mouse interaction for the «Щит» mode. The hit-testing of the sheets is shared
//! with the web editor (`crab_schematic::hit`); the functions here wrap it for the egui types.

use crab_core::{DeviceKind, SheetId, WireEnd};
use crab_schematic::edit::drop_target;
use crab_schematic::hit::{self, Bounds, Hit, Mods};
use crab_schematic::{Align, Document, Format, Item, ItemKind, Lang, Op, Sheet};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Ui, Vec2};

use super::properties::{can_have_contacts, color};
use super::tree::{apply, drop_new, named_by_sheet, sheet_name_offer, Action};
use super::{
    refresh, Cache, DevicePayload, Drag, LayoutEdit, PalettePayload, PanelView, TextPayload,
};
use crate::app::EditorApp;
use crate::i18n::tr;
use crate::icons::Icon;

pub(super) use crab_schematic::edit::drop_refusal;
pub(super) use crab_schematic::hit::{
    movable, port_places, power_feed, rewire_targets, PowerEnd, GRAB,
};

/// Where the page is on the screen: the corner and the scale (points of the screen per unit).
pub(super) struct View {
    pub(super) origin: Pos2,
    pub(super) scale: f32,
}

impl View {
    fn at(&self, (x, y): (f32, f32)) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.scale
    }
}

/// A point of the screen as the point of the page the shared hit-testing takes.
fn at(p: Pos2) -> (f32, f32) {
    (p.x, p.y)
}

/// A box of the page as a rectangle of the screen (in the units of the page).
fn rect(b: Bounds) -> Rect {
    Rect::from_min_size(Pos2::new(b.x, b.y), Vec2::new(b.w, b.h))
}

/// The reference (`/3.C4`) written at the point `p` of the sheet (see [`hit::ref_at`]).
pub(super) fn ref_at(sheet: &Sheet, p: Pos2) -> Option<(Option<usize>, String)> {
    hit::ref_at(sheet, at(p))
}

/// The rectangle of all the operations of an item.
fn item_bounds(sheet: &Sheet, item: &Item) -> Option<Rect> {
    hit::item_bounds(sheet, item).map(rect)
}

/// The symbol under a point of the page, the topmost one.
pub(super) fn symbol_at(sheet: &Sheet, p: Pos2) -> Option<&Item> {
    hit::symbol_at(sheet, at(p))
}

/// The end reference of a supply line under a point (see [`hit::bus_end_at`]).
fn bus_end_at(sheet: &Sheet, p: Pos2, page_w: f32) -> Option<(usize, usize, usize)> {
    hit::bus_end_at(sheet, at(p), page_w)
}

/// The terminal of a control sheet under a point of the page (see [`hit::port_at`]).
pub(super) fn port_at(
    sheet: &Sheet,
    panel: &crab_core::Panel,
    p: Pos2,
    tolerance: f32,
) -> Option<(String, String, (f32, f32))> {
    hit::port_at(sheet, panel, at(p), tolerance)
}

/// The end of a wire under a point of the page (see [`hit::wire_end_at`]).
pub(super) fn wire_end_at(
    sheet: &Sheet,
    p: Pos2,
    tolerance: f32,
) -> Option<(String, WireEnd, (f32, f32))> {
    hit::wire_end_at(sheet, at(p), tolerance)
}

/// The terminal (`DEV:terminal`) of any symbol of the sheet under a point of the page.
fn terminal_at(sheet: &Sheet, panel: &crab_core::Panel, p: Pos2, tolerance: f32) -> Option<String> {
    hit::terminal_at(sheet, panel, at(p), tolerance)
}

/// The wire drawn by hand under a point of the page: its key.
fn link_at(sheet: &Sheet, panel: &crab_core::Panel, p: Pos2, tolerance: f32) -> Option<String> {
    hit::link_at(sheet, panel, at(p), tolerance)
}

/// The wire (any, drawn by hand or worked out) under a point of the page: its key.
fn wire_any_at(sheet: &Sheet, p: Pos2, tolerance: f32) -> Option<String> {
    hit::wire_any_at(sheet, at(p), tolerance)
}

/// The supply line whose horizontal part is under a point of the page: the power sheet (from 0)
/// and the number of the line.
fn bus_hit(sheet: &Sheet, p: Pos2, tolerance: f32) -> Option<(usize, usize)> {
    hit::bus_hit(sheet, at(p), tolerance)
}

/// The part of the rows of a supply line device under a point of the page.
fn line_row_at(sheet: &Sheet, p: Pos2, tolerance: f32) -> Option<(String, String)> {
    hit::line_row_at(sheet, at(p), tolerance)
}

/// The text that can be moved under a point of the page: its layout key.
fn label_at(sheet: &Sheet, p: Pos2) -> Option<&str> {
    hit::label_at(sheet, at(p))
}

/// The rectangle of the text under a point of the page (the same one `label_at` finds).
fn label_rect_at(sheet: &Sheet, p: Pos2) -> Option<Rect> {
    hit::label_rect_at(sheet, at(p)).map(rect)
}

/// The wire whose middle segment is under a point of the page: its key and the height of the
/// segment (see [`hit::bend_at`]).
pub(super) fn bend_at(sheet: &Sheet, p: Pos2, tolerance: f32) -> Option<(&str, f32)> {
    hit::bend_at(sheet, at(p), tolerance)
}

/// The vertical segment at an end of a wire under a point of the page (see [`hit::jog_at`]).
fn jog_at(sheet: &Sheet, p: Pos2, tolerance: f32) -> Option<(&str, bool, bool)> {
    hit::jog_at(sheet, at(p), tolerance)
}

/// What a frame on the sheet picks: the devices whose symbols touch it and the wires with a point
/// in it (keys).
fn group_in(sheet: &Sheet, frame: Rect) -> (Vec<String>, Vec<String>) {
    let b = Bounds::from_min_max(frame.min.x, frame.min.y, frame.max.x, frame.max.y);
    hit::group_in(sheet, b)
}

/// The numbers of the first and the last power sheet of the document (from 1).
fn power_span(document: &Document) -> (usize, usize) {
    let power: Vec<usize> = document
        .sheets
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s.id, Some(crab_core::SheetId::Power(_))))
        .map(|(i, _)| i + 1)
        .collect();
    (
        power.first().copied().unwrap_or(1),
        power.last().copied().unwrap_or(1),
    )
}

/// The supply line `index`/`k` drawn thick, where a wire being drawn would end on it.
fn light_bus(
    painter: &egui::Painter,
    view: &View,
    sheet: &Sheet,
    (index, k): (usize, usize),
    accent: Color32,
) {
    for item in &sheet.items {
        if matches!(&item.kind, ItemKind::Bus { index: i, k: j } if (*i, *j) == (index, k)) {
            for &o in &item.ops {
                if let Some(Op::Line { points, .. }) = sheet.ops.get(o) {
                    let pts: Vec<Pos2> = points.iter().map(|&p| view.at(p)).collect();
                    painter.add(egui::Shape::line(pts, Stroke::new(3.0, accent)));
                }
            }
        }
    }
}

/// Draws the wire `key` of the sheet thick, in the accent colour: it can be moved.
fn light_wire(painter: &egui::Painter, view: &View, sheet: &Sheet, key: &str, accent: Color32) {
    for item in &sheet.items {
        if matches!(&item.kind, ItemKind::Wire { key: k, .. } if k == key) {
            for &o in &item.ops {
                if let Some(Op::Line { points, .. }) = sheet.ops.get(o) {
                    let pts: Vec<Pos2> = points.iter().map(|&p| view.at(p)).collect();
                    painter.add(egui::Shape::line(pts, Stroke::new(2.5, accent)));
                }
            }
        }
    }
}

/// Draws the operations of a sheet.
pub(super) fn draw_ops(painter: &egui::Painter, view: &View, ops: &[Op]) {
    // The font of the editor is a little taller than the drawing font for the same size.
    const FONT: f32 = 0.85;
    let width = |w: f32| (w * view.scale).max(0.6);
    for op in ops {
        match op {
            Op::Line {
                points,
                width: w,
                dashed,
                rgb,
            } => {
                let pts: Vec<Pos2> = points.iter().map(|&p| view.at(p)).collect();
                let stroke = Stroke::new(width(*w), color(*rgb));
                if *dashed {
                    painter.extend(egui::Shape::dashed_line(
                        &pts,
                        stroke,
                        8.0 * view.scale,
                        5.0 * view.scale,
                    ));
                } else {
                    painter.add(egui::Shape::line(pts, stroke));
                }
            }
            Op::Rect {
                x,
                y,
                w,
                h,
                width: lw,
                rgb,
            } => {
                let rect = Rect::from_min_size(view.at((*x, *y)), Vec2::new(*w, *h) * view.scale);
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(width(*lw), color(*rgb)),
                    egui::StrokeKind::Middle,
                );
            }
            Op::Circle {
                x,
                y,
                r,
                width: lw,
                rgb,
            } => {
                painter.circle_stroke(
                    view.at((*x, *y)),
                    r * view.scale,
                    Stroke::new(width(*lw), color(*rgb)),
                );
            }
            Op::Dot { x, y, r, rgb } => {
                painter.circle_filled(view.at((*x, *y)), r * view.scale, color(*rgb));
            }
            Op::Text {
                x,
                y,
                text,
                size,
                align,
                bold,
                turn,
                rgb,
            } => {
                let font = egui::FontId::proportional(size * view.scale * FONT);
                if font.size < 3.0 {
                    continue;
                }
                let at = view.at((*x, *y));
                let ink = color(*rgb);
                // A bold line is the same text printed twice, a hair apart.
                let copies: &[f32] = if *bold { &[0.0, 0.5] } else { &[0.0] };
                if *turn % 4 != 0 {
                    let galley = painter.layout_no_wrap(text.clone(), font, ink);
                    let (w, h) = (galley.size().x, galley.size().y);
                    // Turned counter-clockwise by `turn` quarter turns: the text starts at `start`
                    // (the anchor moved back by the align along the run), its middle line on it.
                    let k = match align {
                        Align::Left => 0.0,
                        Align::Center => 0.5,
                        Align::Right => 1.0,
                    };
                    let run = match *turn % 4 {
                        1 => Vec2::new(0.0, -1.0),
                        2 => Vec2::new(-1.0, 0.0),
                        _ => Vec2::new(0.0, 1.0),
                    };
                    let start = at - run * (w * k);
                    // The galley turns about its top left corner: that corner is moved back by half
                    // the line height in the turned frame.
                    let back = match *turn % 4 {
                        1 => Vec2::new(h / 2.0, 0.0),
                        2 => Vec2::new(0.0, -h / 2.0),
                        _ => Vec2::new(-h / 2.0, 0.0),
                    };
                    let angle = -f32::from(*turn % 4) * std::f32::consts::FRAC_PI_2;
                    for dx in copies {
                        let pos = (start - back) + Vec2::new(*dx, 0.0);
                        painter.add(
                            egui::epaint::TextShape::new(pos, galley.clone(), ink)
                                .with_angle(angle),
                        );
                    }
                } else {
                    let anchor = match align {
                        Align::Left => egui::Align2::LEFT_CENTER,
                        Align::Center => egui::Align2::CENTER_CENTER,
                        Align::Right => egui::Align2::RIGHT_CENTER,
                    };
                    for dx in copies {
                        painter.text(at + Vec2::new(*dx, 0.0), anchor, text, font.clone(), ink);
                    }
                }
            }
        }
    }
}

/// The preview of the sheets (the middle of the window).
pub fn sheet(app: &mut EditorApp, ui: &mut Ui) {
    refresh(app);
    if app.doc.is_none() {
        ui.centered_and_justified(|ui| {
            ui.label(tr("Откройте проект: Файл → Открыть, или создайте новый."));
        });
        return;
    }
    poll_pdf(app, ui);
    rename_offer(app, ui);

    // The cache is taken out while the sheet is drawn: the view state changes meanwhile.
    let Some(cache) = app.panel_view.cache.take() else {
        return;
    };
    draw_sheet(app, ui, &cache);
    app.panel_view.cache = Some(cache);
}

/// Draws the sheet of the preview and handles the mouse on it.
fn draw_sheet(app: &mut EditorApp, ui: &mut Ui, cache: &Cache) {
    let document = match &cache.document {
        Ok(document) if !document.sheets.is_empty() => document,
        Ok(_) => {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(tr(
                    "Листов пока нет. Добавьте в дереве слева ввод питания, автомат и нагрузку: схема появится здесь.",
                ));
            });
            return;
        }
        Err(message) => {
            ui.colored_label(app.theme.palette.error, message);
            return;
        }
    };
    let index = app.panel_view.sheet.min(document.sheets.len() - 1);
    let lang = cache.key.lang;
    let (page_w, page_h) = document.page_size();
    let sheet = &document.sheets[index];

    let (resp, painter) = ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
    let area = resp.rect;
    let view_state = &mut app.panel_view;
    let fit = (area.width() / page_w)
        .min(area.height() / page_h)
        .max(0.01);

    // Zoom around the pointer with the wheel, move with the drag.
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            let old = fit * view_state.zoom;
            let new_zoom = (view_state.zoom * (1.0 + scroll * 0.002)).clamp(1.0, 12.0);
            if let Some(pointer) = resp.hover_pos() {
                let corner = area.min
                    + (area.size() - Vec2::new(page_w, page_h) * old) / 2.0
                    + view_state.pan;
                let on_page = (pointer - corner) / old;
                let new = fit * new_zoom;
                let new_corner = area.min + (area.size() - Vec2::new(page_w, page_h) * new) / 2.0;
                view_state.pan = pointer - on_page * new - new_corner;
            }
            view_state.zoom = new_zoom;
        }
    }
    // Where the page was at the start of the frame: a press on a symbol or on the middle of a
    // wire takes the drag; anything else moves the view.
    let tolerance = 6.0 / (fit * view_state.zoom);
    // A text is moved with Shift held; without it the drag takes the symbol or the wire.
    let shift_held = ui.input(|i| i.modifiers.shift);
    // With Ctrl held the end of a wire is taken to another terminal.
    let ctrl_held = ui.input(|i| i.modifiers.command);
    if resp.drag_started() {
        let scale0 = fit * view_state.zoom;
        let origin0 =
            area.min + (area.size() - Vec2::new(page_w, page_h) * scale0) / 2.0 + view_state.pan;
        view_state.drag = resp.interact_pointer_pos().and_then(|pos| {
            let p = ((pos - origin0) / scale0).to_pos2();
            // What the press takes, in the order the shared hit-testing checks it (a text, the end
            // of a wire with Ctrl, a terminal, a bend, a jog, the rows or a supply line, a contact
            // table with Shift, a symbol). Ctrl needs a project open.
            let panel = app.doc.as_ref().map(|d| &d.project.panel);
            let mods = Mods {
                shift: shift_held,
                ctrl: ctrl_held && app.doc.is_some(),
            };
            let Some(hit) = hit::grab_at(sheet, panel, (p.x, p.y), tolerance, mods) else {
                // Ctrl on empty space draws a frame that picks a group; else the sheet moves. A
                // symbol that cannot be moved (the board) takes the press without a drag.
                let on_symbol = symbol_at(sheet, p).is_some();
                return (ctrl_held && !on_symbol).then_some(Drag::Band { start: (p.x, p.y) });
            };
            let symbol = |key: String| {
                let shift = app
                    .doc
                    .as_ref()
                    .map_or((0.0, 0.0), |d| d.project.panel_layout.shift(&key));
                Drag::Symbol {
                    key,
                    start: (p.x, p.y),
                    shift,
                }
            };
            match hit {
                Hit::Text { id } => Some(symbol(crab_core::panel_layout::text_key(id))),
                Hit::Label { key }
                | Hit::Bus { key, .. }
                | Hit::LineRow { key, .. }
                | Hit::Symbol { key, .. } => Some(symbol(key)),
                Hit::WireEnd { key, end, x, y } => {
                    let doc = app.doc.as_ref()?;
                    let targets = rewire_targets(sheet, &doc.project, &app.lib, &key, end);
                    Some(Drag::Rewire {
                        key,
                        end,
                        at: (x, y),
                        targets,
                    })
                }
                Hit::Port { device, port, x, y } => Some(Drag::Link {
                    from: (device, port),
                    at: (x, y),
                }),
                Hit::Bend { key, .. } => Some(Drag::Bend { key }),
                Hit::Jog {
                    key, start, both, ..
                } => Some(Drag::Jog { key, start, both }),
                // Picks: they do not start a drag.
                Hit::Wire { .. }
                | Hit::Point { .. }
                | Hit::BusEnd { .. }
                | Hit::Ref { .. }
                | Hit::JogLevel { .. } => None,
            }
        });
    }
    if resp.dragged() && view_state.drag.is_none() {
        view_state.pan += resp.drag_delta();
    }
    if let Some((x, y)) = view_state.focus.take() {
        view_state.zoom = view_state.zoom.max(2.5);
        let s = fit * view_state.zoom;
        let centred = area.min + (area.size() - Vec2::new(page_w, page_h) * s) / 2.0;
        view_state.pan = area.center() - (centred + Vec2::new(x, y) * s);
    }
    if view_state.zoom <= 1.001 {
        view_state.zoom = 1.0;
        view_state.pan = Vec2::ZERO;
    }
    let scale = fit * view_state.zoom;
    let origin =
        area.min + (area.size() - Vec2::new(page_w, page_h) * scale) / 2.0 + view_state.pan;
    let view = View { origin, scale };

    let painter = painter.with_clip_rect(area);
    painter.rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
    let paper = Rect::from_min_size(origin, Vec2::new(page_w, page_h) * scale);
    painter.rect_filled(paper, 0.0, Color32::WHITE);
    draw_ops(&painter, &view, &document.frame_ops(index, lang));
    draw_ops(&painter, &view, &sheet.ops);

    // The mouse: what is under it, the drag in progress, the selection.
    let page_at = |pos: Pos2| ((pos - origin) / scale).to_pos2();
    let hover = resp.hover_pos().map(page_at);
    let accent = app.theme.palette.accent;
    let mut layout_edit: Option<LayoutEdit> = None;
    let mut new_link: Option<crab_core::WireLink> = None;
    // A wire between switching devices or to a supply line: the device is fed from there.
    let mut feed_edit: Option<(String, Option<String>)> = None;
    let mut feed_origins: Vec<(String, (f32, f32))> = Vec::new();
    let mut feed_sheet: Option<crab_core::SheetId> = None;
    let mut feed_bus: Option<usize> = None;
    let mut rewire: Option<(String, crab_core::WireEnd, String)> = None;
    let mut remove_link: Option<String> = None;
    // The picked wire deleted (worked out wires are cut) or turned into a break / back into a line.
    let mut wire_delete: Option<String> = None;
    let mut wire_break: Option<(String, bool)> = None;
    let mut wire_unnumber: Option<(String, bool)> = None;
    let mut delete_group: Option<(Vec<String>, Vec<String>)> = None;
    // The arrow keys move the picked devices (Shift: ten times as far): the layout keys of their
    // symbols on this sheet and the step.
    let mut nudge: Option<(Vec<String>, (f32, f32))> = None;
    let mut unplace: Option<String> = None;
    // A contact asked for in the menu of a device on the sheet.
    let mut add_aux: Option<String> = None;
    let mut select = None;
    if let Some(drag) = view_state.drag.clone() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let (Some(pos), true) = (resp.interact_pointer_pos(), resp.dragged()) {
            let p = page_at(pos);
            match &drag {
                Drag::Symbol { key, start, shift } => {
                    // A supply line moves up and down only, its riser sideways only (`move_axes`).
                    let (sideways, up_down) = crab_schematic::edit::move_axes(key);
                    layout_edit = Some(LayoutEdit::Shift {
                        dx: if sideways {
                            shift.0 + p.x - start.0
                        } else {
                            shift.0
                        },
                        key: key.clone(),
                        dy: if up_down {
                            shift.1 + p.y - start.1
                        } else {
                            shift.1
                        },
                    });
                }
                Drag::Bend { key } => {
                    light_wire(&painter, &view, sheet, key, accent);
                    layout_edit = Some(LayoutEdit::Bend {
                        key: key.clone(),
                        y: p.y,
                    });
                }
                Drag::Band { start } => {
                    let r = Rect::from_two_pos(view.at((start.0, start.1)), pos);
                    painter.rect_filled(r, 0.0, ui.visuals().selection.bg_fill.gamma_multiply(0.4));
                    painter.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, ui.visuals().selection.stroke.color),
                        egui::StrokeKind::Inside,
                    );
                }
                Drag::Jog { key, start, both } => {
                    light_wire(&painter, &view, sheet, key, accent);
                    layout_edit = Some(LayoutEdit::Jog {
                        key: key.clone(),
                        start: *start,
                        both: *both,
                        x: Some(p.x),
                    });
                }
                // The wire being drawn follows the pointer.
                // Every terminal it may end in is marked, the one it would end in brighter.
                Drag::Link { at, from } => {
                    let color = ui.visuals().selection.stroke.color;
                    painter.line_segment([view.at(*at), pos], egui::Stroke::new(1.5, color));
                    let target = app
                        .doc
                        .as_ref()
                        .and_then(|d| port_at(sheet, &d.project.panel, p, tolerance * GRAB))
                        .filter(|(device, terminal, _)| {
                            (device.as_str(), terminal.as_str())
                                != (from.0.as_str(), from.1.as_str())
                        });
                    for q in port_places(sheet) {
                        painter.circle_stroke(view.at(q), 4.0, egui::Stroke::new(1.0, color));
                    }
                    // Every supply line of the sheet is a place a wire can end on: they are lit
                    // faintly, the one under the pointer brightly.
                    for item in &sheet.items {
                        if let ItemKind::Bus { index, k } = &item.kind {
                            light_bus(
                                &painter,
                                &view,
                                sheet,
                                (*index, *k),
                                color.gamma_multiply(0.4),
                            );
                        }
                    }
                    if let Some((_, _, q)) = target {
                        painter.circle_filled(view.at(q), 6.0, color.gamma_multiply(0.5));
                        painter.circle_stroke(view.at(q), 6.0, egui::Stroke::new(2.0, color));
                    } else if let Some(hit) = bus_hit(sheet, p, tolerance * GRAB) {
                        // The supply line under the pointer: the wire ends on it.
                        light_bus(&painter, &view, sheet, hit, color);
                    }
                }
                // The end being moved follows the pointer; the terminals it may go to are marked,
                // the one under the pointer brighter.
                Drag::Rewire { at, targets, .. } => {
                    let color = ui.visuals().selection.stroke.color;
                    painter.line_segment([view.at(*at), pos], egui::Stroke::new(1.5, color));
                    for (_, q) in targets {
                        let near = (q.0 - p.x).hypot(q.1 - p.y) <= tolerance * 1.5;
                        let r = if near { 6.0 } else { 4.0 };
                        painter.circle_stroke(view.at(*q), r, egui::Stroke::new(1.5, color));
                    }
                }
            }
        }
        if resp.drag_stopped() {
            view_state.drag = None;
            if let Drag::Band { start } = &drag {
                if let Some(p) = resp.interact_pointer_pos().map(page_at) {
                    let frame = Rect::from_two_pos(Pos2::new(start.0, start.1), p);
                    view_state.group = group_in(sheet, frame);
                    view_state.selected = None;
                    view_state.wire = None;
                }
            } else if let Drag::Rewire { key, end, .. } = &drag {
                // Let go over a terminal: the core decides, a refusal is shown with its reason.
                let target = resp.interact_pointer_pos().map(page_at).and_then(|p| {
                    app.doc
                        .as_ref()
                        .and_then(|d| terminal_at(sheet, &d.project.panel, p, tolerance * 1.5))
                });
                if let Some(target) = target {
                    rewire = Some((key.clone(), *end, target));
                }
            } else if let Drag::Link { from, .. } = &drag {
                // Let go over another terminal: the wire is made.
                let target = resp.interact_pointer_pos().map(page_at).and_then(|p| {
                    app.doc
                        .as_ref()
                        .and_then(|d| port_at(sheet, &d.project.panel, p, tolerance * GRAB))
                });
                let hit_bus = resp.interact_pointer_pos().map(page_at).and_then(|p| {
                    target
                        .is_none()
                        .then(|| bus_hit(sheet, p, tolerance * GRAB))
                        .flatten()
                });
                let end = match (&target, hit_bus.is_some()) {
                    (Some((device, terminal, _)), _) => Some(PowerEnd::Pin(device, terminal)),
                    (None, true) => Some(PowerEnd::Bus),
                    (None, false) => None,
                };
                if let (Some(end), Some(doc)) = (end, app.doc.as_ref()) {
                    feed_edit = power_feed(&doc.project.panel, (&from.0, &from.1), end);
                    if feed_edit.is_some() {
                        feed_origins = crab_schematic::edit::symbol_origins(sheet);
                        feed_sheet = sheet.id;
                        feed_bus = hit_bus.map(|(_, k)| k);
                    }
                }
                // A wire from a terminal that is no pole of a switching device (a module, say) to a
                // supply line joins that line: `bus:<name>`.
                if let (Some((_, k)), None, Some(doc)) = (hit_bus, &feed_edit, app.doc.as_ref()) {
                    let line = crab_schematic::nets::mains(doc.project.panel.supply).get(k);
                    if let Some(line) = line {
                        new_link = Some(crab_core::WireLink {
                            from: format!("{}:{}", from.0, from.1),
                            to: format!("bus:{line}"),
                        });
                    }
                }
                if let (Some((device, terminal, _)), None) = (target, &feed_edit) {
                    if (device.as_str(), terminal.as_str()) != (from.0.as_str(), from.1.as_str()) {
                        new_link = Some(crab_core::WireLink {
                            from: format!("{}:{}", from.0, from.1),
                            to: format!("{device}:{terminal}"),
                        });
                    }
                }
            } else {
                layout_edit = Some(LayoutEdit::End);
            }
        }
        ui.ctx().request_repaint();
    } else if let Some(p) = hover {
        if ctrl_held && wire_end_at(sheet, p, tolerance * 1.5).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
        } else if let Some((_, _, q)) = app
            .doc
            .as_ref()
            .and_then(|d| port_at(sheet, &d.project.panel, p, tolerance * GRAB))
        {
            // The terminal a wire can be drawn from is lit.
            let color = ui.visuals().selection.stroke.color;
            painter.circle_filled(view.at(q), 6.0, color.gamma_multiply(0.5));
            painter.circle_stroke(view.at(q), 6.0, egui::Stroke::new(2.0, color));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if ref_at(sheet, p).is_none() && label_rect_at(sheet, p).is_some() {
            // A text can be picked by a click (its window opens) and moved with Shift held: it is
            // framed.
            if let Some(r) = label_rect_at(sheet, p) {
                let r =
                    Rect::from_min_max(view.at((r.min.x, r.min.y)), view.at((r.max.x, r.max.y)))
                        .expand(2.0);
                painter.rect_stroke(r, 2.0, Stroke::new(1.5, accent), egui::StrokeKind::Outside);
            }
            ui.ctx().set_cursor_icon(if shift_held {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::PointingHand
            });
        } else if ref_at(sheet, p).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if let Some((key, _)) = bend_at(sheet, p, tolerance) {
            // The wire that can be moved is lit.
            light_wire(&painter, &view, sheet, key, accent);
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        } else if let Some(hit) = bus_hit(sheet, p, tolerance) {
            // The supply line that can be moved is lit.
            light_bus(&painter, &view, sheet, hit, accent);
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        } else if let Some((key, ..)) = jog_at(sheet, p, tolerance) {
            light_wire(&painter, &view, sheet, key, accent);
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        } else if let Some(item) = symbol_at(sheet, p).filter(|i| movable(i).is_some()) {
            // The element that can be moved is framed.
            if let Some(r) = item_bounds(sheet, item) {
                let r =
                    Rect::from_min_max(view.at((r.min.x, r.min.y)), view.at((r.max.x, r.max.y)))
                        .expand(3.0);
                painter.rect_stroke(
                    r,
                    2.0,
                    Stroke::new(1.5, accent.gamma_multiply(0.6)),
                    egui::StrokeKind::Outside,
                );
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        } else if let Some(key) = wire_any_at(sheet, p, tolerance) {
            // Any other wire can be picked by a click: it is lit.
            light_wire(&painter, &view, sheet, &key, accent);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    // A right click on the end reference of a supply line edits where the line is carried on to.
    if resp.secondary_clicked() {
        let click = resp.interact_pointer_pos().map(page_at);
        view_state.link_menu = None;
        view_state.unplace_menu = None;
        if let (Some(p), Some(doc)) = (click, app.doc.as_ref()) {
            view_state.link_menu = link_at(sheet, &doc.project.panel, p, tolerance);
            if view_state.link_menu.is_none() {
                // Any device on the sheet has a menu: a hand-placed one can be taken off the
                // sheet, a switching device gets auxiliary contacts.
                view_state.unplace_menu = symbol_at(sheet, p)
                    .and_then(|i| i.device())
                    .filter(|d| {
                        doc.project.panel_layout.placed.contains_key(*d)
                            || doc
                                .project
                                .panel
                                .device(crab_core::split_part(d).0)
                                .is_some_and(|dev| can_have_contacts(dev.kind))
                    })
                    .map(str::to_owned);
            }
        }
        view_state.bus_edit = resp
            .interact_pointer_pos()
            .map(page_at)
            .and_then(|p| {
                // The reference at the end of a line that goes on, or any place of the line.
                bus_end_at(sheet, p, page_w).or_else(|| {
                    let (first_power, _) = power_span(document);
                    bus_hit(sheet, p, tolerance)
                        .map(|(index, k)| (index, k, index + first_power + 1))
                })
            })
            .map(|(index, k, shown)| {
                let manual = app
                    .doc
                    .as_ref()
                    .and_then(|d| d.project.panel_layout.bus_line_to(index, k));
                (index, k, manual.unwrap_or(shown))
            });
        // The rows of a supply line device (`L2.1`): carried on to another sheet the same way.
        view_state.line_edit = if view_state.bus_edit.is_none() {
            click
                .and_then(|p| line_row_at(sheet, p, tolerance))
                .map(|(device, _)| {
                    let manual = app
                        .doc
                        .as_ref()
                        .and_then(|d| d.project.panel_layout.line_to(&device));
                    // Sheets are numbered from 1: the next one by default.
                    let to = manual.unwrap_or(index + 2);
                    (device, to)
                })
        } else {
            None
        };
    }
    if let Some((device, mut to)) = view_state.line_edit.clone() {
        let (_, last_power) = power_span(document);
        resp.context_menu(|ui| {
            ui.label(tr("Продлить линию питания до листа"));
            let changed = ui
                .add(
                    egui::DragValue::new(&mut to)
                        .range(1..=last_power + crab_schematic::power::MAX_EXTRA),
                )
                .changed();
            if changed {
                view_state.line_edit = Some((device.clone(), to));
                layout_edit = Some(LayoutEdit::LineTo {
                    device: device.clone(),
                    to: Some(to),
                });
            }
            if ui.button(tr("Автоматически")).clicked() {
                layout_edit = Some(LayoutEdit::LineTo {
                    device: device.clone(),
                    to: None,
                });
                view_state.line_edit = None;
                ui.close();
            }
        });
    }
    if let Some((index, k, mut to)) = view_state.bus_edit {
        let (first_power, last_power) = power_span(document);
        let here = index + first_power;
        resp.context_menu(|ui| {
            ui.label(tr("Продлить линию питания до листа"));
            let changed = ui
                .add(egui::DragValue::new(&mut to).range(
                    (here + 1)..=(last_power + crab_schematic::power::MAX_EXTRA).max(here + 1),
                ))
                .changed();
            if changed {
                view_state.bus_edit = Some((index, k, to));
                layout_edit = Some(LayoutEdit::BusTo {
                    index,
                    k: Some(k),
                    to: Some(to),
                });
            }
            if ui.button(tr("Все линии этого листа")).clicked() {
                layout_edit = Some(LayoutEdit::BusTo {
                    index,
                    k: None,
                    to: Some(to),
                });
                ui.close();
            }
            if ui.button(tr("Автоматически")).clicked() {
                layout_edit = Some(LayoutEdit::BusTo {
                    index,
                    k: Some(k),
                    to: None,
                });
                view_state.bus_edit = None;
                ui.close();
            }
        });
    }
    if view_state.bus_edit.is_none() && view_state.line_edit.is_none() {
        if let Some(key) = view_state.link_menu.clone() {
            resp.context_menu(|ui| {
                if ui.button(tr("Удалить соединение")).clicked() {
                    remove_link = Some(key.clone());
                    view_state.link_menu = None;
                    ui.close();
                }
            });
        } else if let Some(id) = view_state.unplace_menu.clone() {
            let (placed, of) = app.doc.as_ref().map_or((false, None), |doc| {
                let owner = crab_core::split_part(&id).0;
                (
                    doc.project.panel_layout.placed.contains_key(&id),
                    doc.project
                        .panel
                        .device(owner)
                        .filter(|d| can_have_contacts(d.kind))
                        .map(|d| d.id.clone()),
                )
            });
            resp.context_menu(|ui| {
                if let Some(of) = &of {
                    if ui.button(tr("Добавить доп. контакт")).clicked() {
                        add_aux = Some(of.clone());
                        view_state.unplace_menu = None;
                        ui.close();
                    }
                }
                if placed && ui.button(tr("Убрать с листа")).clicked() {
                    unplace = Some(id.clone());
                    view_state.unplace_menu = None;
                    ui.close();
                }
            });
        }
    }
    // A device dragged from the tree and dropped here is put on the sheet it is dropped on.
    let mut put: Option<(String, SheetId, f32, f32, Option<usize>)> = None;
    // `dnd_release_payload` takes the payload before it looks at its type: each kind is taken
    // only when it is the one being dragged, or the other kind would be dropped on the floor.
    let device_drop = resp
        .dnd_hover_payload::<DevicePayload>()
        .and_then(|_| resp.dnd_release_payload::<DevicePayload>());
    let palette_drop = resp
        .dnd_hover_payload::<PalettePayload>()
        .and_then(|_| resp.dnd_release_payload::<PalettePayload>());
    if let Some(payload) = device_drop {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let at = page_at(pos);
            let id = payload.0.clone();
            if let Some(why) = drop_refusal(&document.sheets, &document.coil_at, &id) {
                view_state.problem = Some(tr(why).to_owned());
            } else {
                // On a title or a table sheet the device goes on the first control sheet, which is
                // shown, so that it can be put in place and wired.
                let (target, number, (x, y)) = drop_target(document, index, (at.x, at.y));
                if sheet.id.is_none() {
                    view_state.goto = Some(SheetId::Control(0));
                }
                put = Some((id, target, x, y, number));
            }
        }
    }
    // An entry of the palette dropped here: a new device is made where it is dropped.
    let mut made: Option<(PalettePayload, SheetId, Option<usize>, f32, f32)> = None;
    // A supply line dropped on a switching device: it stands on the output of that device.
    let mut add_line: Option<String> = None;
    if let Some(payload) = palette_drop {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let at = page_at(pos);
            if payload.kind == DeviceKind::Line {
                match symbol_at(sheet, at)
                    .and_then(|item| item.device())
                    .map(|d| crab_core::split_part(d).0.to_owned())
                {
                    Some(on) => add_line = Some(on),
                    None => {
                        view_state.problem =
                            Some(tr("Линию питания бросают на аппарат на листе").to_owned());
                    }
                }
            } else {
                // On a title or a table sheet: the first control sheet, which is shown. Before there
                // is one its number is not known: the coil is named like any device.
                let (target, number, (x, y)) = drop_target(document, index, (at.x, at.y));
                if sheet.id.is_none() {
                    view_state.goto = Some(SheetId::Control(0));
                }
                made = Some((*payload, target, number, x, y));
            }
        }
    }
    // «Текст» of the palette dropped here: a free text where it is dropped, picked at once.
    let text_drop = resp
        .dnd_hover_payload::<TextPayload>()
        .and_then(|_| resp.dnd_release_payload::<TextPayload>());
    if text_drop.is_some() {
        let at = ui.input(|i| i.pointer.interact_pos()).map(page_at);
        match (sheet.id, at, app.doc.as_mut()) {
            (Some(target), Some(at), Some(doc)) => {
                let made =
                    doc.edit_panel_layout(None, |l| l.add_text(target, at.x, at.y, tr("Текст")));
                match made {
                    Some(id) => {
                        view_state.text = Some(id);
                        view_state.selected = None;
                        view_state.label = None;
                    }
                    None => view_state.problem = Some(tr("Слишком много надписей").to_owned()),
                }
            }
            _ => {
                view_state.problem = Some(
                    tr("Текст ставится на лист схемы, не на титульный лист и не на таблицу")
                        .to_owned(),
                );
            }
        }
    }
    // A click on a reference goes to the sheet and the zone it names.
    let mut jump: Option<(usize, String)> = None;
    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos().map(page_at) {
            if let Some((target, zone)) = ref_at(sheet, p) {
                jump = Some((target.map_or(index, |n| n.saturating_sub(1)), zone));
            } else if let Some(id) = label_at(sheet, p)
                .and_then(crab_core::text_of_key)
                .filter(|_| !shift_held)
            {
                // A free text: its properties are on the right.
                view_state.text = Some(id);
                view_state.selected = None;
                view_state.label = None;
                view_state.group = Default::default();
                view_state.wire = None;
            } else if let Some(key) = label_at(sheet, p).filter(|_| shift_held) {
                // A text is clicked with Shift held: a small window by it has its properties
                // (turn, size). With Shift held it is dragged to move it.
                if let Some(r) = label_rect_at(sheet, p) {
                    view_state.label_anchor = (r.min.x, r.max.y);
                }
                let size = sheet
                    .items
                    .iter()
                    .find(|i| matches!(&i.kind, ItemKind::Label { key: k } if k == key))
                    .and_then(|i| i.ops.first())
                    .and_then(|&o| match sheet.ops.get(o)? {
                        Op::Text { size, .. } => Some(*size),
                        _ => None,
                    })
                    .unwrap_or(17.0);
                view_state.label = Some((key.to_owned(), size));
                view_state.selected = None;
            } else {
                view_state.label = None;
                view_state.text = None;
                // A part (`K1/coil`) selects its device.
                select = symbol_at(sheet, p)
                    .and_then(|i| i.device())
                    .map(|d| crab_core::split_part(d).0.to_owned());
                view_state.group = Default::default();
                // Else a click on a wire picks it.
                view_state.wire = if select.is_none() {
                    wire_any_at(sheet, p, tolerance)
                } else {
                    None
                };
            }
        }
    }
    // The cell «Наименование» of the title block: a double click edits the caption of the sheet.
    let (cx, cy, cw, ch) = document.page.title_cell();
    let title_cell = Rect::from_min_size(egui::pos2(cx, cy), Vec2::new(cw, ch));
    let in_title = |pos: Pos2| title_cell.contains(page_at(pos));
    if let Some(id) = sheet.id {
        if resp.hover_pos().is_some_and(in_title) {
            let screen = Rect::from_min_size(
                origin + title_cell.min.to_vec2() * scale,
                title_cell.size() * scale,
            );
            painter.rect_stroke(
                screen,
                2.0,
                egui::Stroke::new(1.0, accent),
                egui::StrokeKind::Inside,
            );
            resp.clone()
                .on_hover_text(tr("Двойной щелчок — изменить наименование листа"));
        }
        if resp.double_clicked() && resp.interact_pointer_pos().is_some_and(in_title) {
            let text = app
                .doc
                .as_ref()
                .and_then(|d| d.project.panel_layout.caption(id))
                .unwrap_or(&sheet.title)
                .to_owned();
            view_state.caption_edit = Some((id, text));
        }
    }
    if let Some((id, text)) = view_state
        .caption_edit
        .as_mut()
        .filter(|(e, _)| Some(*e) == sheet.id)
    {
        let id = *id;
        let screen = Rect::from_min_size(
            origin + title_cell.min.to_vec2() * scale,
            title_cell.size() * scale,
        );
        let field = ui.put(
            screen.shrink(2.0),
            egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER),
        );
        if !field.has_focus() && !field.lost_focus() {
            field.request_focus();
        }
        let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if field.lost_focus() || cancel {
            let text = text.trim().to_owned();
            view_state.caption_edit = None;
            if let (false, Some(doc)) = (cancel, app.doc.as_mut()) {
                if doc.project.panel_layout.caption(id).unwrap_or("") != text {
                    doc.edit_panel_layout(None, |l| l.set_caption(id, &text));
                }
            }
        }
    }
    if resp.double_clicked() && !resp.interact_pointer_pos().is_some_and(in_title) {
        if let Some((key, _)) = resp
            .interact_pointer_pos()
            .and_then(|pos| bend_at(sheet, page_at(pos), tolerance))
        {
            layout_edit = Some(LayoutEdit::ResetBend {
                key: key.to_owned(),
            });
        } else if let Some((key, start, _)) = resp
            .interact_pointer_pos()
            .and_then(|pos| jog_at(sheet, page_at(pos), tolerance))
        {
            // A double click puts the wire back: both of its ends.
            layout_edit = Some(LayoutEdit::Jog {
                key: key.to_owned(),
                start,
                both: true,
                x: None,
            });
        } else if let Some(device) = resp
            .interact_pointer_pos()
            .and_then(|pos| symbol_at(sheet, page_at(pos)))
            .and_then(|item| item.device())
        {
            // A double click on a module opens the element it is made from (the window checks
            // that the device is a module).
            view_state.edit_element_of = Some(device.to_owned());
        }
    }
    // The symbols of the selected device are framed.
    // The group picked by a frame is framed, its wires drawn thick; Delete removes it.
    let (group_devices, group_wires) = view_state.group.clone();
    if !group_devices.is_empty() || !group_wires.is_empty() {
        for item in &sheet.items {
            match &item.kind {
                ItemKind::Symbol { device, .. }
                    if group_devices
                        .iter()
                        .any(|d| d == crab_core::split_part(device).0) =>
                {
                    if let Some(r) = item_bounds(sheet, item) {
                        let r = Rect::from_min_max(
                            view.at((r.min.x, r.min.y)),
                            view.at((r.max.x, r.max.y)),
                        )
                        .expand(3.0);
                        painter.rect_stroke(
                            r,
                            2.0,
                            Stroke::new(1.5, accent),
                            egui::StrokeKind::Outside,
                        );
                    }
                }
                ItemKind::Wire { key, .. } if group_wires.contains(key) => {
                    for &o in &item.ops {
                        if let Some(Op::Line { points, .. }) = sheet.ops.get(o) {
                            let pts: Vec<Pos2> = points.iter().map(|&p| view.at(p)).collect();
                            painter.add(egui::Shape::line(pts, Stroke::new(3.0, accent)));
                        }
                    }
                }
                _ => {}
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Delete)) && !ui.ctx().text_edit_focused() {
            delete_group = Some((group_devices, group_wires));
        }
    } else if let (Some(id), false) = (view_state.text, ui.ctx().text_edit_focused()) {
        if let Some(r) = sheet
            .items
            .iter()
            .find(|i| matches!(&i.kind, ItemKind::Label { key } if crab_core::text_of_key(key) == Some(id)))
            .and_then(|i| item_bounds(sheet, i))
        {
            let screen = Rect::from_min_max(view.at((r.min.x, r.min.y)), view.at((r.max.x, r.max.y)));
            painter.rect_stroke(screen.expand(3.0), 2.0, Stroke::new(1.5, accent), egui::StrokeKind::Outside);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
            if let Some(doc) = app.doc.as_mut() {
                doc.edit_panel_layout(None, |l| l.remove_text(id));
            }
            view_state.text = None;
        }
    } else if view_state.wire.is_none() && !ui.ctx().text_edit_focused() {
        // Delete takes away the device that is picked.
        if let Some(id) = view_state.selected.clone() {
            if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                delete_group = Some((vec![id], Vec::new()));
            }
        }
    }
    if !ui.ctx().text_edit_focused() {
        let (dx, dy, fast) = ui.input(|i| {
            let step = |minus: egui::Key, plus: egui::Key| {
                f32::from(i.key_pressed(plus)) - f32::from(i.key_pressed(minus))
            };
            (
                step(egui::Key::ArrowLeft, egui::Key::ArrowRight),
                step(egui::Key::ArrowUp, egui::Key::ArrowDown),
                i.modifiers.shift,
            )
        });
        if dx != 0.0 || dy != 0.0 {
            let owners: Vec<String> = if view_state.group.0.is_empty() {
                view_state.selected.iter().cloned().collect()
            } else {
                view_state.group.0.clone()
            };
            // A coil picked by itself moves alone.
            let coil_only = view_state.coil && view_state.group.0.is_empty();
            let mut keys: Vec<String> = sheet
                .items
                .iter()
                .filter_map(|item| {
                    let (device, key) = movable(item)?;
                    let (owner, part) = crab_core::split_part(device);
                    let picked = owners.iter().any(|o| o == owner)
                        && (!coil_only || part == Some(crab_core::COIL))
                        && part != Some("table");
                    picked.then_some(key)
                })
                .collect();
            // A picked free text moves the same way.
            keys.extend(view_state.text.map(crab_core::text_key));
            if !keys.is_empty() {
                let step = if fast { 50.0 } else { 5.0 };
                nudge = Some((keys, (dx * step, dy * step)));
            }
        }
    }
    // The picked wire is drawn thick, with the buttons «Удалить» and «Превратить в ссылку».
    if let Some(key) = view_state.wire.clone() {
        let mut here = false;
        for item in &sheet.items {
            if matches!(&item.kind, ItemKind::Wire { key: k, .. } if *k == key) {
                for &o in &item.ops {
                    if let Some(Op::Line { points, .. }) = sheet.ops.get(o) {
                        here = true;
                        let pts: Vec<Pos2> = points.iter().map(|&p| view.at(p)).collect();
                        painter.add(egui::Shape::line(pts, Stroke::new(3.0, accent)));
                    }
                }
            }
        }
        if here {
            let broken = app
                .doc
                .as_ref()
                .is_some_and(|d| d.project.panel_layout.is_broken(&key));
            let unnumbered = app
                .doc
                .as_ref()
                .is_some_and(|d| d.project.panel.wire_numbers.get(&key) == Some(&0));
            egui::Area::new(ui.make_persistent_id("panel_wire_bar"))
                .fixed_pos(area.left_top() + Vec2::new(8.0, 8.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("{} {key}", tr("Связь")));
                            if ui.button(tr("Удалить")).clicked() {
                                wire_delete = Some(key.clone());
                            }
                            let title = if broken {
                                tr("Вернуть линией")
                            } else {
                                tr("Превратить в ссылку")
                            };
                            if ui.button(title).clicked() {
                                wire_break = Some((key.clone(), !broken));
                            }
                            let number_title = if unnumbered {
                                tr("Нумеровать")
                            } else {
                                tr("Не нумеровать")
                            };
                            if ui.button(number_title).clicked() {
                                wire_unnumber = Some((key.clone(), !unnumbered));
                            }
                        });
                    });
                });
        }
        if ui.input(|i| i.key_pressed(egui::Key::Delete)) && here {
            wire_delete = Some(key);
        }
    }
    if let Some(chosen) = &view_state.selected {
        for item in &sheet.items {
            if item.device().map(|d| crab_core::split_part(d).0) == Some(chosen.as_str()) {
                if let Some(r) = item_bounds(sheet, item) {
                    let r = Rect::from_min_max(
                        view.at((r.min.x, r.min.y)),
                        view.at((r.max.x, r.max.y)),
                    )
                    .expand(3.0);
                    painter.rect_stroke(
                        r,
                        2.0,
                        Stroke::new(1.5, accent),
                        egui::StrokeKind::Outside,
                    );
                }
            }
        }
    }
    if let Some((on, zone)) = &view_state.highlight {
        if *on == index {
            if let Some((x, y, w, h)) = document.zone_rect(zone) {
                let rect = Rect::from_min_size(view.at((x, y)), Vec2::new(w, h) * scale);
                let accent = app.theme.palette.accent;
                painter.rect_filled(rect, 0.0, accent.gamma_multiply(0.18));
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(2.0, accent),
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
    if let Some((sheet_index, zone)) = jump {
        if sheet_index < document.sheets.len() {
            view_state.focus = document
                .zone_rect(&zone)
                .map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0));
            view_state.sheet = sheet_index;
            view_state.highlight = Some((sheet_index, zone));
        }
    }
    let reset_bend = matches!(layout_edit, Some(LayoutEdit::ResetBend { .. }));
    if resp.double_clicked() && !reset_bend {
        view_state.zoom = 1.0;
        view_state.pan = Vec2::ZERO;
        view_state.highlight = None;
    }
    if let Some(id) = select {
        if app
            .doc
            .as_ref()
            .is_some_and(|d| d.project.panel.device(&id).is_some())
        {
            view_state.selected = Some(id);
            view_state.coil = false;
            view_state.label = None;
            view_state.text = None;
        }
    }
    // The window of the picked text: turn by 90° in one click, the size of the font, back to
    // the drawn place and look.
    if let (Some((key, drawn)), Some(doc)) = (view_state.label.clone(), app.doc.as_mut()) {
        let anchor = view.at(view_state.label_anchor) + Vec2::new(0.0, 6.0);
        let mut close = false;
        egui::Area::new(ui.make_persistent_id("panel_label_window"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let (turn, size) = doc.project.panel_layout.label_style(&key);
                    let mut size_now = if size > 0.0 { size } else { drawn };
                    let mut turn_now = turn;
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        if ui.button(tr("Повернуть на 90°")).clicked() {
                            // Each click is a quarter turn on: 0, 90, 180, 270 and back to 0.
                            turn_now = (turn_now + 1) % 4;
                            changed = true;
                        }
                        ui.label(tr("Размер шрифта"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut size_now)
                                    .range(4.0..=80.0)
                                    .speed(0.5),
                            )
                            .changed();
                        if ui.small_button("×").clicked() {
                            close = true;
                        }
                    });
                    if changed {
                        let stored = if (size_now - drawn).abs() < 0.5 {
                            0.0
                        } else {
                            size_now
                        };
                        doc.edit_panel_layout(Some(format!("style:{key}")), |l| {
                            l.set_label_style(&key, turn_now, stored);
                        });
                    }
                    let (dx, dy) = doc.project.panel_layout.shift(&key);
                    let moved = dx != 0.0 || dy != 0.0 || turn_now != 0 || size_now != drawn;
                    if ui
                        .add_enabled(moved, egui::Button::new(tr("Вернуть положение и вид")))
                        .clicked()
                    {
                        doc.edit_panel_layout(None, |l| l.clear_symbol(&key));
                    }
                });
            });
        if close {
            view_state.label = None;
        }
    }
    if let (Some(edit), Some(doc)) = (layout_edit, app.doc.as_mut()) {
        apply_layout_edit(doc, edit);
    }
    if let (Some((key, end, target)), Some(doc)) = (rewire, app.doc.as_mut()) {
        let lib = &app.lib;
        match doc.edit_panel_project(None, |p| crab_core::rewire(p, lib, &key, end, &target)) {
            Ok(()) => app.panel_view.problem = None,
            Err(message) => {
                // The device of the moved end is selected so the reason shows in its properties.
                let moved = key.split_once('>').map(|(a, b)| match end {
                    crab_core::WireEnd::From => a,
                    crab_core::WireEnd::To => b,
                });
                if let Some(device) = moved.map(crab_core::link_device) {
                    app.panel_view.selected = Some(device.to_owned());
                    app.panel_view.coil = false;
                }
                app.panel_view.problem = Some(message);
            }
        }
    }
    if let Some(doc) = app.doc.as_mut() {
        if let Some(link) = new_link {
            let _ = doc.edit_panel::<(), ()>(None, |p| {
                if !p.links.contains(&link) {
                    p.links.push(link);
                }
                Ok(())
            });
        }
        if let Some((device, parent)) = feed_edit {
            let lib = app.lib.clone();
            match doc.edit_panel_project(None, |p| {
                p.panel.feed_from(&device, parent.as_deref())?;
                if let Some(k) = feed_bus {
                    crab_schematic::edit::set_bus_phase(&mut p.panel, &device, k);
                }
                crab_schematic::edit::keep_sheet_places(p, &lib, feed_sheet, &feed_origins);
                Ok(())
            }) {
                Ok(()) => app.panel_view.problem = None,
                Err(message) => app.panel_view.problem = Some(message),
            }
        }
        if let Some(key) = remove_link {
            let _ = doc.edit_panel::<(), ()>(None, |p| {
                p.links.retain(|l| l.key() != key);
                Ok(())
            });
        }
        if let Some(key) = wire_delete {
            let _ = doc.edit_panel::<(), ()>(None, |p| {
                if p.links.iter().any(|l| l.key() == key) {
                    p.links.retain(|l| l.key() != key);
                } else if !p.cut.contains(&key) {
                    p.cut.push(key.clone());
                }
                Ok(())
            });
            doc.edit_panel_layout(None, |l| l.set_broken(&key, false));
            app.panel_view.wire = None;
        }
        if let Some((keys, (dx, dy))) = nudge {
            doc.edit_panel_layout(Some("nudge".to_owned()), |l| {
                for key in &keys {
                    let (x, y) = l.shift(key);
                    l.set_shift(key, x + dx, y + dy);
                }
            });
        }
        if let Some((devices, wires)) = delete_group {
            let _ = doc.edit_panel::<(), ()>(None, |p| {
                for key in &wires {
                    crab_schematic::edit::delete_wire(p, key);
                }
                for id in &devices {
                    p.remove(id);
                }
                Ok(())
            });
            app.panel_view.group = Default::default();
            app.panel_view.selected = None;
            app.panel_view.wire = None;
        }
        if let Some((key, broken)) = wire_break {
            doc.edit_panel_layout(None, |l| l.set_broken(&key, broken));
        }
        if let Some((key, off)) = wire_unnumber {
            // `0` keeps the wire out of the numbering; taking it away gives the wire a number.
            let _ = doc.edit_panel::<_, ()>(None, |p| {
                if off {
                    p.wire_numbers.insert(key.clone(), 0);
                } else {
                    p.wire_numbers.remove(&key);
                }
                Ok(())
            });
        }
        if let Some(id) = unplace {
            doc.edit_panel_layout(None, |l| l.unplace(&id));
        }
        if let Some(on) = add_line {
            match doc.edit_panel(None, |p| p.add_line(&on)) {
                Ok(id) => {
                    app.panel_view.selected = Some(id);
                    app.panel_view.coil = false;
                    app.panel_view.problem = None;
                }
                Err(message) => app.panel_view.problem = Some(message),
            }
        }
        if let Some((payload, on, number, x, y)) = made {
            let elements = app.panel_view.elements.clone();
            let id = doc
                .edit_panel_project::<_, ()>(None, |p| {
                    Ok(drop_new(p, &elements, payload, on, number, (x, y)))
                })
                .unwrap_or_default();
            app.panel_view.selected = Some(id);
            app.panel_view.coil = payload.part == crab_schematic::PalettePart::Coil;
            app.panel_view.problem = None;
        }
        if let Some((id, target, x, y, number)) = put {
            doc.edit_panel_layout(None, |l| l.place(&id, target, x, y));
            // A coil put on another sheet is offered its designation by that sheet.
            let (owner, part) = crab_core::split_part(&id);
            let by_sheet = part.is_none()
                && doc
                    .project
                    .panel
                    .device(owner)
                    .is_some_and(|d| named_by_sheet(d.kind));
            if part == Some(crab_core::COIL) || by_sheet {
                let kind = doc.project.panel.device(owner).map(|d| d.kind);
                app.panel_view.rename_offer = match (kind, number) {
                    (Some(kind), Some(number))
                        if named_by_sheet(kind)
                            || matches!(kind, DeviceKind::Contactor | DeviceKind::Relay) =>
                    {
                        sheet_name_offer(owner, kind, &doc.project.panel, number)
                            .map(|new| (owner.to_owned(), new, doc.panel_revision))
                    }
                    _ => None,
                };
            }
            app.panel_view.selected = Some(id);
            app.panel_view.coil = false;
        }
    }
    if let Some(of) = add_aux {
        apply(app, Some(Action::AddAux(of)));
    }
}

/// Puts a change of the layout made by the mouse into the document.
fn apply_layout_edit(doc: &mut crate::doc::Doc, edit: LayoutEdit) {
    match edit {
        LayoutEdit::Shift { key, dx, dy } => {
            doc.edit_panel_layout(Some(format!("shift:{key}")), |l| l.set_shift(&key, dx, dy));
        }
        LayoutEdit::Bend { key, y } => {
            doc.edit_panel_layout(Some(format!("bend:{key}")), |l| l.set_bend(&key, Some(y)));
        }
        LayoutEdit::Jog {
            key,
            start,
            both,
            x,
        } => {
            doc.edit_panel_layout(Some(format!("jog:{key}:{start}:{both}")), |l| {
                l.set_jog(&key, start, x);
                if both {
                    l.set_jog(&key, !start, x);
                }
            });
        }
        LayoutEdit::ResetBend { key } => {
            doc.edit_panel_layout(None, |l| l.set_bend(&key, None));
        }
        LayoutEdit::BusTo { index, k, to } => {
            doc.edit_panel_layout(Some(format!("busto:{index}:{k:?}")), |l| match k {
                Some(k) => l.set_bus_line_to(index, k, to),
                None => l.set_bus_to(index, to),
            });
        }
        LayoutEdit::LineTo { device, to } => {
            doc.edit_panel_layout(Some(format!("lineto:{device}")), |l| {
                l.set_line_to(&device, to);
            });
        }
        LayoutEdit::End => doc.end_edit(),
    }
}

/// Makes the PDF of the panel next to the project file, `<name>_panel.pdf`, in a thread.
fn start_pdf(
    project: crab_core::Project,
    lib: crab_core::Library,
    lang: Lang,
    format: Format,
) -> std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = (|| {
            let dir = project
                .path
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_default();
            let out = dir.join(format!("{}_panel.pdf", project.display_name()));
            let pdf = crab_schematic::render_pdf_in(&project, &lib, lang, format)
                .map_err(|e| e.to_string())?;
            std::fs::write(&out, pdf).map_err(|e| e.to_string())?;
            Ok(out)
        })();
        let _ = tx.send(result);
    });
    rx
}

/// The buttons of the shown sheet: a new free sheet, removing a free sheet.
fn sheet_controls(
    view: &mut PanelView,
    doc: &mut Option<crate::doc::Doc>,
    ui: &mut Ui,
    shown: Option<SheetId>,
    free_count: usize,
) {
    let Some(doc) = doc else {
        return;
    };
    if crate::md::icon_button(ui, Icon::Add, tr("Добавить свободный лист"), true, false).clicked()
    {
        let id = SheetId::Free(free_count);
        let caption = format!("{} {}", tr("Схема"), free_count + 1);
        doc.edit_panel_layout(None, |l| l.set_caption(id, &caption));
        view.goto = Some(id);
        view.caption_edit = None;
    }
    if let Some(SheetId::Free(k)) = shown {
        if crate::md::icon_button(ui, Icon::Delete, tr("Удалить лист"), true, false)
            .on_hover_text(tr(
                "Удалить этот свободный лист; устройства с него вернутся в дерево, следующие листы сдвинутся",
            ))
            .clicked()
        {
            doc.edit_panel_layout(None, |l| l.remove_free_sheet(k));
            view.caption_edit = None;
        }
    }
}

/// The titles and ids of the sheets of the cached document.
fn sheet_list(app: &EditorApp) -> (Vec<String>, Vec<Option<SheetId>>) {
    let Some(cache) = &app.panel_view.cache else {
        return (Vec::new(), Vec::new());
    };
    cache.document.as_ref().map_or_else(
        |_| (Vec::new(), Vec::new()),
        |d| {
            (
                d.sheets.iter().map(|s| s.title.clone()).collect(),
                d.sheets.iter().map(|s| s.id).collect(),
            )
        },
    )
}

/// The navigation through the sheets (in the toolbar of the window in the «Щит» mode).
pub fn sheet_nav(app: &mut EditorApp, ui: &mut Ui) {
    let (titles, ids) = sheet_list(app);
    let free_count = ids
        .iter()
        .filter(|id| matches!(id, Some(SheetId::Free(_))))
        .count();
    let view = &mut app.panel_view;
    let count = titles.len();
    if crate::md::icon_button(
        ui,
        Icon::ChevronLeft,
        tr("Предыдущий лист"),
        view.sheet > 0,
        false,
    )
    .clicked()
    {
        view.sheet -= 1;
        view.highlight = None;
    }
    let shown = titles.get(view.sheet).map_or_else(String::new, |t| {
        format!("{} / {count}  {t}", view.sheet + 1)
    });
    egui::ComboBox::from_id_salt("panel_sheet")
        .selected_text(shown)
        .width(260.0)
        .show_ui(ui, |ui| {
            for (i, title) in titles.iter().enumerate() {
                if ui
                    .selectable_value(&mut view.sheet, i, format!("{} {title}", i + 1))
                    .clicked()
                {
                    view.highlight = None;
                }
            }
        });
    if crate::md::icon_button(
        ui,
        Icon::ChevronRight,
        tr("Следующий лист"),
        view.sheet + 1 < count,
        false,
    )
    .clicked()
    {
        view.sheet += 1;
        view.highlight = None;
    }
    // A new free sheet and removing the shown free sheet.
    let shown = ids.get(view.sheet).copied().flatten();
    sheet_controls(view, &mut app.doc, ui, shown, free_count);
}

/// The properties of the schema (nothing selected): the language, the format, the layout and
/// the PDF.
pub fn sheet_settings(app: &mut EditorApp, ui: &mut Ui) {
    let (titles, _) = sheet_list(app);
    let Some(cache) = &app.panel_view.cache else {
        return;
    };
    let errors = cache.report.errors().count();
    let count = titles.len();
    let view = &mut app.panel_view;
    egui::Grid::new("panel_sheet_settings")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("Язык"));
            ui.horizontal(|ui| {
                let mut lang = view.language();
                ui.selectable_value(&mut lang, Lang::Ru, "RU");
                ui.selectable_value(&mut lang, Lang::En, "EN");
                if lang != view.language() {
                    view.lang = Some(lang);
                }
            });
            ui.end_row();
            ui.label(tr("Формат"));
            ui.horizontal(|ui| {
                let before = view.format;
                ui.selectable_value(&mut view.format, Format::A3, "A3");
                ui.selectable_value(&mut view.format, Format::A4, "A4");
                if view.format != before {
                    // The chosen size is kept with the project.
                    let code = if view.format == Format::A4 { "a4" } else { "" };
                    if let Some(doc) = &mut app.doc {
                        doc.edit_panel_layout(None, |l| l.format = code.to_owned());
                    }
                }
            });
            ui.end_row();
        });
    ui.add_space(6.0);
    if let Some(doc) = &mut app.doc {
        let layout = &doc.project.panel_layout;
        let any = !layout.symbols.is_empty()
            || !layout.wires.is_empty()
            || !layout.bus_to.is_empty()
            || !layout.placed.is_empty();
        if view.confirm_reset {
            ui.label(tr("Убрать всё, что расставлено вручную?"));
            ui.horizontal(|ui| {
                if crate::md::filled(ui, tr("Да, разложить")).clicked() {
                    doc.edit_panel_layout(None, |l| {
                        l.clear_all();
                        l.placed.clear();
                    });
                    view.confirm_reset = false;
                }
                if crate::md::text(ui, tr("Отмена")).clicked() {
                    view.confirm_reset = false;
                }
            });
        } else if crate::md::button(
            ui,
            crate::md::Kind::Tonal,
            None,
            tr("Разложить заново всё"),
            any,
        )
        .on_hover_text(tr(
            "Вернуть все символы и провода на автоматические места и убрать с листов то, что положено вручную (подписи листов остаются)",
        ))
        .clicked()
        {
            view.confirm_reset = true;
        }
    }
    ui.add_space(6.0);
    let busy = view.pdf_job.is_some();
    ui.horizontal(|ui| {
        if crate::md::button(
            ui,
            crate::md::Kind::Filled,
            Some(Icon::Download),
            tr("Собрать PDF"),
            !busy && count > 0,
        )
        .clicked()
        {
            if let Some(doc) = &app.doc {
                view.pdf_result = None;
                view.pdf_job = Some(start_pdf(
                    doc.project.clone(),
                    app.lib.clone(),
                    view.language(),
                    view.format,
                ));
            }
        }
        if busy {
            ui.spinner();
        }
    });
    match &view.pdf_result {
        Some(Ok(path)) => {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            ui.label(crate::i18n::fmt(tr("Готово: {0}"), &[&name]))
                .on_hover_text(path.display().to_string());
        }
        Some(Err(e)) => {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        None => {}
    }
    if errors > 0 {
        let message = crate::i18n::fmt(tr("Ошибок в щите: {0}"), &[&errors]);
        ui.colored_label(ui.visuals().warn_fg_color, message);
    }
}

/// Polls the PDF job: it runs whether the properties are shown or not.
fn poll_pdf(app: &mut EditorApp, ui: &Ui) {
    use std::sync::mpsc::TryRecvError;
    let view = &mut app.panel_view;
    match view.pdf_job.as_ref().map(|j| j.try_recv()) {
        Some(Ok(done)) => {
            view.pdf_result = Some(done);
            view.pdf_job = None;
        }
        Some(Err(TryRecvError::Disconnected)) => {
            view.pdf_result = Some(Err(tr("PDF не собран").to_owned()));
            view.pdf_job = None;
        }
        Some(Err(TryRecvError::Empty)) => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        None => {}
    }
}

/// The offer to rename a coil moved to another sheet, above the sheet while it stands.
fn rename_offer(app: &mut EditorApp, ui: &mut Ui) {
    let Some((old, new, revision)) = app.panel_view.rename_offer.clone() else {
        return;
    };
    let Some(doc) = &mut app.doc else {
        return;
    };
    let view = &mut app.panel_view;
    // Any later change of the panel (an undo, another edit, another project) takes it back:
    // the coil may no longer stand on that sheet, or the name may be taken.
    if doc.panel_revision != revision || doc.project.panel.device(&old).is_none() {
        view.rename_offer = None;
        return;
    }
    let sheet = new
        .get(1..)
        .and_then(|s| s.split_once('.'))
        .map_or_else(String::new, |(n, _)| n.to_owned());
    ui.horizontal(|ui| {
        ui.label(crate::i18n::fmt(
            tr("Катушка перенесена на лист {0}. Переименовать -{1} в -{2}?"),
            &[&sheet, &old, &new],
        ));
        if crate::md::filled(ui, tr("Переименовать")).clicked() {
            match doc.edit_panel_project(None, |p| crab_core::rename_device(p, &old, &new)) {
                Ok(()) => {
                    view.selected = Some(new.clone());
                    view.problem = None;
                }
                Err(message) => view.problem = Some(message),
            }
            view.rename_offer = None;
        }
        if crate::md::text(ui, tr("Оставить")).clicked() {
            view.rename_offer = None;
        }
    });
    ui.separator();
}
