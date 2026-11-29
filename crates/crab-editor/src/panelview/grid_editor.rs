//! The grid of an element (spec panel-elements, task 10): a small window area with a box of cells,
//! the kinds of pins on the left, pins dragged onto the border of the box. While a pin is dragged,
//! the free places of the border light up.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crab_core::panel_element::{GroupKind, Side};
use crab_core::panel_grid::{nearest_place, side_len, MAX_CELLS, MIN_COLS, MIN_ROWS};

use super::canvas::{draw_ops, View};
use super::element_form::{kind_name, Drag, ElementForm};
use crate::i18n::tr;

/// Size of a cell on the screen.
const CELL: f32 = 26.0;
/// Room around the box for the pins and their names outside.
const MARGIN: f32 = 36.0;
/// How far from the border, in cells, a dragged pin still finds a place.
const REACH: f32 = 0.9;

fn kind_color(kind: GroupKind, ui: &Ui) -> Color32 {
    match kind {
        GroupKind::Power => Color32::from_rgb(210, 70, 60),
        GroupKind::Bus => Color32::from_rgb(70, 130, 220),
        GroupKind::Inputs => Color32::from_rgb(70, 170, 100),
        GroupKind::Outputs => Color32::from_rgb(225, 145, 40),
        GroupKind::Plain => ui.visuals().text_color(),
    }
}

/// The point of the border where the pin `(side, cell)` stands.
fn pin_pos(origin: Pos2, (cols, rows): (u16, u16), side: Side, cell: u16) -> Pos2 {
    let along = (f32::from(cell) + 0.5) * CELL;
    match side {
        Side::Top => origin + Vec2::new(along, 0.0),
        Side::Bottom => origin + Vec2::new(along, f32::from(rows) * CELL),
        Side::Left => origin + Vec2::new(0.0, along),
        Side::Right => origin + Vec2::new(f32::from(cols) * CELL, along),
    }
}

pub(super) fn grid_editor(ui: &mut Ui, form: &mut ElementForm) {
    ui.strong(tr("Выводы"));
    ui.label(tr("Перетащите вывод слева на границу рамки"));
    let name_id = ui.scope_id().with("element_pin_name");
    let mut focus_name = false;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(130.0);
            for kind in [GroupKind::Plain, GroupKind::Power, GroupKind::Bus] {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(120.0, 24.0), Sense::drag());
                let color = kind_color(kind, ui);
                ui.painter()
                    .rect_stroke(rect, 3.0, Stroke::new(1.5, color), StrokeKind::Inside);
                ui.painter()
                    .circle_filled(rect.left_center() + Vec2::new(12.0, 0.0), 4.0, color);
                ui.painter().text(
                    rect.left_center() + Vec2::new(26.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    tr(kind_name(kind)),
                    egui::FontId::proportional(13.0),
                    ui.visuals().text_color(),
                );
                if resp.drag_started() {
                    form.drag = Some(Drag::New(kind));
                }
                resp.on_hover_cursor(egui::CursorIcon::Grab);
            }
            ui.add_space(6.0);
            let (mut cols, mut rows) = (form.cols, form.rows);
            ui.horizontal(|ui| {
                ui.label(tr("Ширина"));
                ui.add(egui::DragValue::new(&mut cols).range(MIN_COLS..=MAX_CELLS));
            });
            ui.horizontal(|ui| {
                ui.label(tr("Высота"));
                ui.add(egui::DragValue::new(&mut rows).range(MIN_ROWS..=MAX_CELLS));
            });
            if (cols, rows) != (form.cols, form.rows) {
                form.resize(cols, rows);
            }
            ui.add_space(6.0);
            if let Some(mut at) = form.svg_at.filter(|_| !form.svg.is_empty()) {
                // The drawing: its rectangle in cells, its turn, and the frame of the box.
                ui.label(tr("Рисунок"));
                let before = at;
                for (name, value) in [
                    ("X", &mut at.x),
                    ("Y", &mut at.y),
                    (tr("Ширина"), &mut at.w),
                    (tr("Высота"), &mut at.h),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.add(egui::DragValue::new(value).speed(0.02).fixed_decimals(1));
                    });
                }
                ui.horizontal(|ui| {
                    ui.label(tr("Угол"));
                    ui.add(
                        egui::DragValue::new(&mut at.angle)
                            .range(0.0..=359.0)
                            .speed(1.0)
                            .suffix("°"),
                    );
                });
                if (at.x, at.y, at.w, at.h) != (before.x, before.y, before.w, before.h) {
                    form.place_svg((at.x, at.y, at.w, at.h));
                }
                if at.angle != before.angle {
                    if let Some(own) = form.svg_at.as_mut() {
                        own.angle = at.angle.rem_euclid(360.0);
                    }
                }
                if ui.button(tr("Повернуть на 90°")).clicked() {
                    form.turn_svg();
                }
                let mut framed = !form.frameless;
                if ui.checkbox(&mut framed, tr("Рамка")).changed() {
                    form.frameless = !framed;
                }
                ui.add_space(6.0);
            }
            if let Some(i) = form.selected.filter(|i| *i < form.pins.len()) {
                ui.label(tr("Имя вывода"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.pins[i].name)
                        .id(name_id)
                        .desired_width(120.0),
                );
                ui.label(tr("Подпись группы"));
                ui.add(egui::TextEdit::singleline(&mut form.pins[i].caption).desired_width(120.0));
                if ui.button(tr("Убрать вывод")).clicked() {
                    form.remove_pin(i);
                }
            }
        });
        draw_box(ui, form, &mut focus_name);
    });
    if focus_name {
        ui.memory_mut(|m| m.request_focus(name_id));
    }
}

fn draw_box(ui: &mut Ui, form: &mut ElementForm, focus_name: &mut bool) {
    let size = Vec2::new(
        f32::from(form.cols) * CELL + 2.0 * MARGIN,
        f32::from(form.rows) * CELL + 2.0 * MARGIN,
    );
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let origin = area.min + Vec2::splat(MARGIN);
    let dims = (form.cols, form.rows);
    let box_rect = Rect::from_min_size(
        origin,
        Vec2::new(f32::from(form.cols) * CELL, f32::from(form.rows) * CELL),
    );
    let ink = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let painter = ui.painter_at(area);
    // The cells.
    let grid = Stroke::new(1.0, weak.gamma_multiply(0.35));
    for c in 0..=form.cols {
        let x = origin.x + f32::from(c) * CELL;
        painter.line_segment(
            [
                Pos2::new(x, box_rect.top()),
                Pos2::new(x, box_rect.bottom()),
            ],
            grid,
        );
    }
    for r in 0..=form.rows {
        let y = origin.y + f32::from(r) * CELL;
        painter.line_segment(
            [
                Pos2::new(box_rect.left(), y),
                Pos2::new(box_rect.right(), y),
            ],
            grid,
        );
    }
    // Without a frame nothing is drawn round the box: only the cells show where it is.
    if !form.frameless {
        painter.rect_stroke(box_rect, 0.0, Stroke::new(2.0, ink), StrokeKind::Middle);
    }
    if form.svg_at.is_some() && !form.svg.is_empty() {
        svg_layer(ui, form, origin, &painter);
    }
    // Captions of the groups: the name of the first pin of a group.
    for pin in &form.pins {
        if pin.caption.is_empty() {
            continue;
        }
        let at = pin_pos(origin, dims, pin.side, pin.cell);
        let (offset, align) = match pin.side {
            Side::Top => (Vec2::new(0.0, 22.0), egui::Align2::LEFT_CENTER),
            Side::Bottom => (Vec2::new(0.0, -22.0), egui::Align2::LEFT_CENTER),
            Side::Left => (Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER),
            Side::Right => (Vec2::new(-16.0, 0.0), egui::Align2::RIGHT_CENTER),
        };
        painter.text(
            at + offset,
            align,
            &pin.caption,
            egui::FontId::proportional(11.0),
            weak,
        );
    }
    let pointer = ui.ctx().input(|i| i.pointer.latest_pos());
    let dragging = form.drag;
    let moving = match dragging {
        Some(Drag::Move(i)) => Some(i),
        _ => None,
    };
    // Where the dragged pin would land.
    let target = dragging.and_then(|_| {
        let p = pointer?;
        let (side, cell) = nearest_place(
            form.cols,
            form.rows,
            ((p.x - origin.x) / CELL, (p.y - origin.y) / CELL),
            REACH,
        )?;
        form.is_free(side, cell, moving).then_some((side, cell))
    });
    // The free places light up while something is dragged.
    if dragging.is_some() {
        for side in [Side::Top, Side::Bottom, Side::Left, Side::Right] {
            for cell in 0..side_len(side, form.cols, form.rows) {
                if !form.is_free(side, cell, moving) {
                    continue;
                }
                let at = pin_pos(origin, dims, side, cell);
                let green = Color32::from_rgb(60, 190, 90);
                if target == Some((side, cell)) {
                    painter.circle_filled(at, 7.0, green);
                } else {
                    painter.circle_stroke(at, 6.0, Stroke::new(1.5, green));
                }
            }
        }
    }
    // The pins; each can be selected, renamed by a double click and dragged.
    for i in 0..form.pins.len() {
        let pin = form.pins[i].clone();
        let at = pin_pos(origin, dims, pin.side, pin.cell);
        let resp = ui.interact(
            Rect::from_center_size(at, Vec2::splat(16.0)),
            ui.scope_id().with(("element_pin", i)),
            Sense::click_and_drag(),
        );
        if resp.drag_started() {
            form.drag = Some(Drag::Move(i));
            form.selected = Some(i);
        } else if resp.clicked() {
            form.selected = Some(i);
        }
        if resp.double_clicked() {
            form.selected = Some(i);
            *focus_name = true;
        }
        let color = kind_color(pin.kind, ui);
        let faded = moving == Some(i);
        painter.circle_filled(
            at,
            5.0,
            if faded {
                color.gamma_multiply(0.3)
            } else {
                color
            },
        );
        if form.selected == Some(i) {
            painter.circle_stroke(at, 8.0, Stroke::new(1.5, color));
        }
        let (offset, align) = match pin.side {
            Side::Top => (Vec2::new(0.0, -14.0), egui::Align2::CENTER_CENTER),
            Side::Bottom => (Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER),
            Side::Left => (Vec2::new(-10.0, 0.0), egui::Align2::RIGHT_CENTER),
            Side::Right => (Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER),
        };
        painter.text(
            at + offset,
            align,
            &pin.name,
            egui::FontId::proportional(12.0),
            ink,
        );
    }
    // The dragged pin follows the pointer; letting go drops it on the lit place.
    if let (Some(drag), Some(p)) = (dragging, pointer) {
        let color = match drag {
            Drag::New(kind) => kind_color(kind, ui),
            Drag::Move(i) => form.pins.get(i).map_or(ink, |p| kind_color(p.kind, ui)),
        };
        ui.painter().circle_filled(p, 5.0, color);
    }
    if dragging.is_some() && ui.ctx().input(|i| i.pointer.any_released()) {
        if let (Some(drag), Some((side, cell))) = (dragging, target) {
            form.drop_at(drag, side, cell);
        }
        form.drag = None;
    }
}

/// The drawing over the cells: on a light ground in its rectangle, dragged by its body and resized
/// by its corners, both snapped to tenths of a cell.
fn svg_layer(ui: &mut Ui, form: &mut ElementForm, origin: Pos2, painter: &egui::Painter) {
    let Some(at) = form.svg_at else {
        return;
    };
    let rect = Rect::from_min_size(
        origin + Vec2::new(at.x, at.y) * CELL,
        Vec2::new(at.w, at.h) * CELL,
    );
    // The outline and the corner handles show only while the pointer is over the drawing.
    let hovered = ui
        .ctx()
        .input(|i| i.pointer.latest_pos())
        .is_some_and(|p| rect.expand(6.0).contains(p));
    let ops = crab_schematic::drawing_ops(&form.drawing_def());
    let view = View {
        origin,
        scale: CELL / crab_schematic::CELL_PX,
    };
    // The drawing is in the colour of the sheet (dark): it needs a light ground to be seen.
    painter.rect_filled(rect, 0.0, Color32::from_rgb(245, 245, 240));
    draw_ops(painter, &view, &ops);
    let accent = ui.visuals().selection.stroke.color;
    if hovered {
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0, accent), StrokeKind::Middle);
    }
    let to_cells = |p: Pos2| ((p.x - origin.x) / CELL, (p.y - origin.y) / CELL);
    // The body moves the drawing; the pointer keeps its place in the rectangle.
    let body_id = ui.scope_id().with("svg_body");
    let resp = ui.interact(rect.shrink(6.0), body_id, Sense::drag());
    if let (true, Some(p)) = (resp.dragged(), resp.interact_pointer_pos()) {
        let grab = ui.data_mut(|d| d.get_temp::<(f32, f32)>(body_id));
        let (gx, gy) = grab.unwrap_or_else(|| {
            let (px, py) = to_cells(p);
            let g = (px - at.x, py - at.y);
            ui.data_mut(|d| d.insert_temp(body_id, g));
            g
        });
        let (px, py) = to_cells(p);
        form.place_svg((px - gx, py - gy, at.w, at.h));
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove_temp::<(f32, f32)>(body_id));
    }
    // Each corner resizes the drawing against the opposite corner.
    let corners = [
        (rect.left_top(), rect.right_bottom()),
        (rect.right_top(), rect.left_bottom()),
        (rect.right_bottom(), rect.left_top()),
        (rect.left_bottom(), rect.right_top()),
    ];
    for (i, (corner, opposite)) in corners.into_iter().enumerate() {
        let handle = Rect::from_center_size(corner, Vec2::splat(10.0));
        if hovered {
            painter.rect_filled(handle, 1.0, accent);
        }
        let id = ui.scope_id().with(("svg_corner", i));
        let resp = ui.interact(handle, id, Sense::drag());
        if let (true, Some(p)) = (resp.dragged(), resp.interact_pointer_pos()) {
            let (px, py) = to_cells(p);
            let (ox, oy) = to_cells(opposite);
            let (x0, x1) = (px.min(ox), px.max(ox));
            let (y0, y1) = (py.min(oy), py.max(oy));
            form.place_svg((x0, y0, x1 - x0, y1 - y0));
        }
    }
}
