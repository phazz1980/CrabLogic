//! Material widgets (`specs/material-ui`, stage 3): filled, tonal and text buttons with a light
//! gradient fill, icon buttons and toggles, the FAB, the card and the switch. One look for the
//! whole editor: the colours come from the theme (`install`), so the widgets follow it.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Sense, Shape, Stroke,
    Ui, Vec2,
};

use crate::icons::{self, Icon};
use crate::theme::Theme;

/// Colours of the widgets, taken from the theme once when it is applied.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// Fills get a light vertical gradient.
    pub gradient: bool,
    pub primary: Color32,
    pub on_primary: Color32,
    pub tonal: Color32,
    pub on_tonal: Color32,
    pub container: Color32,
    pub on_container: Color32,
    pub surface: Color32,
    pub on_surface: Color32,
    pub outline: Color32,
}

fn style_id() -> egui::Id {
    egui::Id::unique("md_style")
}

/// Black or white text, whichever reads better on `fill`.
fn readable_on(fill: Color32) -> Color32 {
    let white = crate::material::contrast(Color32::WHITE, fill);
    let black = crate::material::contrast(Color32::BLACK, fill);
    if white >= black {
        Color32::WHITE
    } else {
        Color32::from_gray(20)
    }
}

/// The widget colours of `theme`: the Material roles for a Material theme, the nearest ones from
/// the palette for the others.
pub fn style_of(theme: &Theme, gradient: bool) -> Style {
    let p = &theme.palette;
    match theme.seed {
        Some(seed) => {
            let s = crate::material::scheme(seed, theme.dark);
            Style {
                gradient,
                primary: s.primary,
                on_primary: s.on_primary,
                tonal: s.secondary_container,
                on_tonal: s.on_secondary_container,
                container: s.primary_container,
                on_container: s.on_primary_container,
                surface: s.surface_container_low,
                on_surface: s.on_surface,
                outline: s.outline,
            }
        }
        None => {
            let tonal = p.ui_faint.lerp_to_gamma(p.accent, 0.25);
            let container = p.ui_faint.lerp_to_gamma(p.accent, 0.4);
            Style {
                gradient: false,
                primary: p.accent,
                on_primary: readable_on(p.accent),
                tonal,
                on_tonal: p.text,
                container,
                on_container: p.text,
                surface: p.ui_window,
                on_surface: p.text,
                outline: p.weak,
            }
        }
    }
}

/// Stores the widget colours of `theme` in the context; called when a theme is applied.
pub fn install(ctx: &egui::Context, theme: &Theme, gradient: bool) {
    let style = style_of(theme, gradient && theme.seed.is_some());
    ctx.data_mut(|d| d.insert_temp(style_id(), style));
}

/// The widget colours in use (from the visuals when no theme was installed, as in tests).
pub fn style(ui: &Ui) -> Style {
    if let Some(s) = ui.ctx().data(|d| d.get_temp::<Style>(style_id())) {
        return s;
    }
    let v = ui.visuals();
    let primary = v.selection.stroke.color;
    Style {
        gradient: false,
        primary,
        on_primary: readable_on(primary),
        tonal: v.widgets.inactive.weak_bg_fill,
        on_tonal: v.text_color(),
        container: v.widgets.hovered.weak_bg_fill,
        on_container: v.text_color(),
        surface: v.window_fill,
        on_surface: v.text_color(),
        outline: v.weak_text_color(),
    }
}

/// The ends of the light gradient of a fill: a little lighter above, a little darker below.
pub fn gradient_of(fill: Color32) -> (Color32, Color32) {
    (
        fill.lerp_to_gamma(Color32::WHITE, 0.14),
        fill.lerp_to_gamma(Color32::BLACK, 0.08),
    )
}

/// A rounded rectangle filled with a vertical gradient, with an anti-aliased edge `feather` wide.
pub fn rounded_gradient(
    rect: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
    feather: f32,
) -> Shape {
    const STEPS: usize = 6;
    let r = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -90.0f32),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0),
        (Pos2::new(rect.left() + r, rect.bottom() - r), 90.0),
        (Pos2::new(rect.left() + r, rect.top() + r), 180.0),
    ];
    let height = rect.height().max(1.0);
    let at = |y: f32| top.lerp_to_gamma(bottom, ((y - rect.top()) / height).clamp(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    let center = rect.center();
    mesh.colored_vertex(center, at(center.y));
    let half = feather / 2.0;
    let mut count = 0u32;
    for (c, from) in corners {
        for i in 0..=STEPS {
            let a = (from + 90.0 * i as f32 / STEPS as f32).to_radians();
            let n = Vec2::new(a.cos(), a.sin());
            let p = c + n * r;
            mesh.colored_vertex(p - n * half, at(p.y));
            mesh.colored_vertex(p + n * half, Color32::TRANSPARENT);
            count += 1;
        }
    }
    for i in 0..count {
        let j = (i + 1) % count;
        let (inner, outer) = (1 + 2 * i, 2 + 2 * i);
        let (inner2, outer2) = (1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, inner, inner2);
        mesh.add_triangle(inner, outer, outer2);
        mesh.add_triangle(inner, outer2, inner2);
    }
    Shape::mesh(mesh)
}

/// Paints a filled rounded rectangle, with the light gradient when `style.gradient` is on.
pub fn paint_fill(ui: &Ui, style: &Style, rect: Rect, radius: f32, fill: Color32) {
    if style.gradient {
        let (top, bottom) = gradient_of(fill);
        let feather = 1.0 / ui.ctx().pixels_per_point();
        ui.painter()
            .add(rounded_gradient(rect, radius, top, bottom, feather));
    } else {
        ui.painter().rect_filled(rect, radius, fill);
    }
}

/// The state layer of a widget: the content colour over the fill, 8 % on hover, 12 % on press.
fn state_layer(response: &Response, content: Color32) -> Option<Color32> {
    let amount = if response.is_pointer_button_down_on() {
        0.12
    } else if response.hovered() || response.has_focus() {
        0.08
    } else {
        return None;
    };
    Some(content.gamma_multiply(amount))
}

/// The font of the button captions: Roboto Medium when it is installed.
fn label_font(ui: &Ui, size: f32) -> FontId {
    let medium = FontFamily::Name("medium".into());
    let has = ui.fonts(|f| f.families().contains(&medium));
    FontId::new(
        size,
        if has {
            medium
        } else {
            FontFamily::Proportional
        },
    )
}

/// How a button is filled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The main action of a window: the primary colour.
    Filled,
    /// A secondary action: the tonal container colour.
    Tonal,
    /// A minor action: no fill, the primary colour for the text.
    Text,
}

/// A Material button: an optional icon and a caption. Disabled buttons are greyed out.
pub fn button(ui: &mut Ui, kind: Kind, icon: Option<Icon>, text: &str, enabled: bool) -> Response {
    let s = style(ui);
    let (fill, content) = match kind {
        Kind::Filled => (Some(s.primary), s.on_primary),
        Kind::Tonal => (Some(s.tonal), s.on_tonal),
        Kind::Text => (None, s.primary),
    };
    let (fill, content) = if enabled {
        (fill, content)
    } else {
        (
            fill.map(|_| s.on_surface.gamma_multiply(0.12)),
            s.on_surface.gamma_multiply(0.38),
        )
    };
    let font = label_font(ui, 14.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, content);
    let icon_size = 18.0;
    let pad = if kind == Kind::Text { 12.0 } else { 16.0 };
    let lead = if icon.is_some() {
        12.0 + icon_size + 8.0
    } else {
        pad
    };
    let height = ui.spacing().interact_size.y.max(32.0);
    let width = (lead + galley.size().x + pad).max(48.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    if ui.is_rect_visible(rect) {
        let radius = height / 2.0;
        if let Some(fill) = fill {
            paint_fill(ui, &s, rect, radius, fill);
        }
        if enabled {
            if let Some(layer) = state_layer(&response, content) {
                ui.painter().rect_filled(rect, radius, layer);
            }
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                radius + 2.0,
                Stroke::new(2.0, s.primary),
                egui::StrokeKind::Outside,
            );
        }
        let mut x = rect.left() + lead;
        if let Some(icon) = icon {
            let r = Rect::from_center_size(
                egui::pos2(rect.left() + 12.0 + icon_size / 2.0, rect.center().y),
                egui::vec2(icon_size, icon_size),
            );
            icons::paint(ui.painter(), r, icon, content);
        } else {
            x = rect.center().x - galley.size().x / 2.0;
        }
        let pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, content);
    }
    response
}

/// The main action of a window («ОК», «Сохранить»).
pub fn filled(ui: &mut Ui, text: &str) -> Response {
    button(ui, Kind::Filled, None, text, true)
}

/// A secondary action.
pub fn tonal(ui: &mut Ui, text: &str) -> Response {
    button(ui, Kind::Tonal, None, text, true)
}

/// A minor action («Отмена»).
pub fn text(ui: &mut Ui, text: &str) -> Response {
    button(ui, Kind::Text, None, text, true)
}

/// The size of the icon buttons of the toolbars.
pub const ICON_SIZE: f32 = 30.0;

/// An icon button with a hover hint; a selected one keeps a tonal fill and the primary colour.
pub fn icon_button(ui: &mut Ui, icon: Icon, hint: &str, enabled: bool, selected: bool) -> Response {
    icon_button_sized(ui, icon, hint, enabled, selected, ICON_SIZE)
}

/// A small icon button that shows whether it is on (the title-bar toggles of the windows).
pub fn icon_button_small(ui: &mut Ui, icon: Icon, hint: &str, selected: bool) -> Response {
    icon_button_sized(ui, icon, hint, true, selected, 24.0)
}

/// A small icon button (the «+» of a group in the tree).
pub fn small_icon_button(ui: &mut Ui, icon: Icon, hint: &str, enabled: bool) -> Response {
    icon_button_sized(ui, icon, hint, enabled, false, 22.0)
}

fn icon_button_sized(
    ui: &mut Ui,
    icon: Icon,
    hint: &str,
    enabled: bool,
    selected: bool,
    size: f32,
) -> Response {
    let s = style(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), sense);
    if ui.is_rect_visible(rect) {
        let radius = (size * 0.27).round();
        let content = if !enabled {
            s.on_surface.gamma_multiply(0.38)
        } else if selected {
            s.on_container
        } else {
            s.on_surface
        };
        if selected {
            paint_fill(ui, &s, rect, radius, s.container);
        }
        if enabled {
            if let Some(layer) = state_layer(&response, content) {
                ui.painter().rect_filled(rect, radius, layer);
            }
        }
        let side = size * 0.66;
        let r = Rect::from_center_size(rect.center(), egui::vec2(side, side));
        icons::paint(ui.painter(), r, icon, content);
    }
    if hint.is_empty() {
        response
    } else {
        response.on_hover_text(hint)
    }
}

/// An icon button that turns `value` on and off.
pub fn icon_toggle(ui: &mut Ui, value: &mut bool, icon: Icon, hint: &str) -> Response {
    let mut response = icon_button(ui, icon, hint, true, *value);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
}

/// The floating action button: the main action of a screen, a large rounded square with a shadow.
pub fn fab(ui: &mut Ui, icon: Icon, hint: &str) -> Response {
    let s = style(ui);
    let size = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) {
        let radius = 14.0;
        let shadow = egui::Shadow {
            offset: [0, 3],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(if response.hovered() { 70 } else { 45 }),
        };
        ui.painter()
            .add(shadow.as_shape(rect, CornerRadius::same(radius as u8)));
        paint_fill(ui, &s, rect, radius, s.container);
        if let Some(layer) = state_layer(&response, s.on_container) {
            ui.painter().rect_filled(rect, radius, layer);
        }
        let r = Rect::from_center_size(rect.center(), egui::vec2(24.0, 24.0));
        icons::paint(ui.painter(), r, icon, s.on_container);
    }
    response.on_hover_text(hint)
}

/// An outlined card around `add`: a rounded frame on the surface colour.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let s = style(ui);
    egui::Frame::new()
        .fill(s.surface)
        .stroke(Stroke::new(1.0, s.outline.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(6, 3))
        .show(ui, add)
}

/// A section of a side panel: a full-width outlined card with a gap below it.
pub fn section<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let inner = card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        add(ui)
    })
    .inner;
    ui.add_space(2.0);
    inner
}

/// A row of one item (a block of the library): a little padding, no frame.
pub fn item_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
}

/// A row of one item (an entry of a palette): no frame, a light rounded highlight under the
/// pointer.
pub fn item_card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    // The highlight goes under the row, but its size is known only after the row is laid out.
    let slot = ui.painter().add(Shape::Noop);
    let inner = item_row(ui, add);
    if ui.rect_contains_pointer(inner.response.rect) {
        highlight(ui, slot, inner.response.rect);
    }
    inner
}

/// A row of the tree: a selectable label with the hover highlight of the rows.
pub fn row(ui: &mut Ui, selected: bool, text: impl Into<egui::WidgetText>) -> Response {
    let slot = ui.painter().add(Shape::Noop);
    let response = ui.selectable_label(selected, text);
    if ui.rect_contains_pointer(response.rect) {
        highlight(ui, slot, response.rect);
    }
    response
}

/// Fills the reserved shape `slot` with the hover highlight of a row over `rect`.
pub fn highlight(ui: &Ui, slot: egui::layers::ShapeIdx, rect: Rect) {
    let s = style(ui);
    ui.painter().set(
        slot,
        Shape::rect_filled(rect, 6.0, s.tonal.gamma_multiply(0.6)),
    );
}

/// A Material switch: a track with a thumb that grows when it is on.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let s = style(ui);
    let size = egui::vec2(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        let radius = rect.height() / 2.0;
        if *on {
            paint_fill(ui, &s, rect, radius, s.primary);
        } else {
            ui.painter().rect(
                rect,
                radius,
                s.tonal.gamma_multiply(0.6),
                Stroke::new(1.5, s.outline),
                egui::StrokeKind::Inside,
            );
        }
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        let thumb = egui::lerp(radius * 0.5..=radius * 0.75, t);
        let center = egui::pos2(x, rect.center().y);
        if let Some(layer) = state_layer(&response, s.on_surface) {
            ui.painter().circle_filled(center, radius + 2.0, layer);
        }
        let color = if *on { s.on_primary } else { s.outline };
        ui.painter().circle_filled(center, thumb, color);
    }
    response
}

/// The width of the navigation rail.
pub const RAIL_WIDTH: f32 = 64.0;

/// An item of the navigation rail: an icon in a pill (filled when `selected`) and a caption below.
pub fn rail_item(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let s = style(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(RAIL_WIDTH, 56.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let pill = Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 18.0),
            egui::vec2(52.0, 30.0),
        );
        let content = if selected {
            s.on_container
        } else {
            s.on_surface
        };
        if selected {
            paint_fill(ui, &s, pill, 15.0, s.container);
        }
        if let Some(layer) = state_layer(&response, content) {
            ui.painter().rect_filled(pill, 15.0, layer);
        }
        let r = Rect::from_center_size(pill.center(), egui::vec2(22.0, 22.0));
        icons::paint(ui.painter(), r, icon, content);
        let font = label_font(ui, 12.0);
        let color = if selected {
            s.on_surface
        } else {
            s.on_surface.gamma_multiply(0.75)
        };
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
        let pos = egui::pos2(rect.center().x - galley.size().x / 2.0, pill.bottom() + 3.0);
        ui.painter().galley(pos, galley, color);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_run_headless_with_and_without_a_theme() {
        for theme in [
            None,
            Some(crate::theme::material(
                Color32::from_rgb(65, 105, 225),
                false,
            )),
            Some(crate::theme::material(
                Color32::from_rgb(65, 105, 225),
                true,
            )),
            Some(crate::theme::light()),
        ] {
            let ctx = egui::Context::default();
            if let Some(t) = &theme {
                install(&ctx, t, true);
            }
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                filled(ui, "ОК");
                tonal(ui, "Применить");
                text(ui, "Отмена");
                button(ui, Kind::Filled, Some(Icon::Save), "Сохранить", false);
                icon_button(ui, Icon::Play, "Пуск", true, true);
                let mut on = false;
                icon_toggle(ui, &mut on, Icon::Debug, "");
                fab(ui, Icon::Add, "Добавить");
                small_icon_button(ui, Icon::Add, "", true);
                card(ui, |ui| ui.label("карточка"));
                section(ui, |ui| ui.label("раздел"));
                item_card(ui, |ui| ui.label("элемент"));
                switch(ui, &mut on);
                rail_item(ui, Icon::Logic, "Логика", true);
            });
            out.textures_delta.clear();
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn the_gradient_mesh_covers_the_rect_and_fades_out_at_the_edge() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(80.0, 32.0));
        let Shape::Mesh(mesh) = rounded_gradient(rect, 16.0, Color32::WHITE, Color32::BLACK, 1.0)
        else {
            panic!("not a mesh");
        };
        assert!(mesh.is_valid());
        let bounds = mesh.calc_bounds();
        assert!(bounds.expand(0.01).contains_rect(rect.shrink(0.5)));
        assert!(mesh
            .vertices
            .iter()
            .any(|v| v.color == Color32::TRANSPARENT));
    }

    #[test]
    fn a_classic_theme_gets_readable_button_text() {
        for theme in [crate::theme::light(), crate::theme::dark()] {
            let s = style_of(&theme, true);
            assert!(!s.gradient);
            assert!(crate::material::contrast(s.on_primary, s.primary) >= 3.0);
        }
    }
}
