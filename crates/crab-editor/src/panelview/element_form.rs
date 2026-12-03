//! The form of an element of the user («Новый элемент», spec panel-elements, task 6): name, the
//! letters of the designation, groups of terminals (caption, kind, side, names of the terminals)
//! and the data fields. The logic is here and tested; the window is `element_window`.

use std::path::Path;

use crab_core::panel_element::{elements_dir, ElementDef, ElementField, GroupKind, Side, SvgAt};
use crab_core::panel_grid::{
    apply, pins_of, side_len, size_of, GridPin, MAX_CELLS, MIN_COLS, MIN_ROWS,
};

use crate::i18n::tr;

/// What the mouse drags over the grid: a new pin of a kind, or a pin that stands already.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Drag {
    New(GroupKind),
    Move(usize),
}

/// The element being made or changed.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ElementForm {
    /// The id of the element being changed; `None` for a new one.
    pub original: Option<String>,
    pub name: String,
    pub prefix: String,
    /// The size of the box in cells and the terminals on its border (the grid).
    pub cols: u16,
    pub rows: u16,
    pub pins: Vec<GridPin>,
    /// The pin the side panel edits.
    pub selected: Option<usize>,
    pub drag: Option<Drag>,
    /// Data fields: the name and the caption.
    pub fields: Vec<(String, String)>,
    /// The text of the SVG drawn inside the box (empty: none) and what of it cannot be drawn.
    pub svg: String,
    pub svg_notes: Vec<String>,
    /// Where the drawing stands in the box (cells) and how it is turned; set while there is a drawing.
    pub svg_at: Option<SvgAt>,
    /// The frame of the box is not drawn.
    pub frameless: bool,
    /// Why the last save was refused.
    pub error: Option<String>,
}

impl ElementForm {
    /// The form of a new element: a box with the two terminals of the supply on the top.
    pub fn new() -> Self {
        let pin = |cell, name: &str, caption: &str| GridPin {
            side: Side::Top,
            cell,
            kind: GroupKind::Power,
            name: name.to_owned(),
            caption: caption.to_owned(),
        };
        Self {
            original: None,
            name: String::new(),
            prefix: "A".to_owned(),
            cols: 6,
            rows: 4,
            pins: vec![pin(0, "L", "Питание"), pin(1, "N", "")],
            selected: None,
            drag: None,
            fields: Vec::new(),
            svg: String::new(),
            svg_notes: Vec::new(),
            svg_at: None,
            frameless: false,
            error: None,
        }
    }

    /// The form of an element that exists.
    pub fn from_def(def: &ElementDef) -> Self {
        let (cols, rows) = size_of(def);
        Self {
            original: Some(def.id.clone()),
            name: def.name.clone(),
            prefix: def.prefix.clone(),
            cols,
            rows,
            pins: pins_of(def),
            selected: None,
            drag: None,
            fields: def
                .fields
                .iter()
                .map(|f| (f.name.clone(), f.caption.clone()))
                .collect(),
            svg: def.svg.clone(),
            svg_notes: crab_schematic::check_svg(&def.svg).unwrap_or_default(),
            svg_at: (!def.svg.is_empty()).then(|| {
                def.grid
                    .svg_at
                    .unwrap_or_else(|| SvgAt::centered(cols, rows))
            }),
            frameless: def.grid.frameless,
            error: None,
        }
    }

    /// The element as far as the drawing is concerned: what the grid shows over its cells.
    pub fn drawing_def(&self) -> ElementDef {
        ElementDef {
            svg: self.svg.clone(),
            grid: crab_core::panel_element::Grid {
                cols: self.cols,
                rows: self.rows,
                cells: Vec::new(),
                svg_at: self.svg_at,
                frameless: self.frameless,
            },
            ..Default::default()
        }
    }

    /// Puts the drawing into the rectangle `(x, y, w, h)` of the box, snapped to tenths of a cell and
    /// kept inside the box, and at least two tenths large.
    pub fn place_svg(&mut self, (x, y, w, h): (f32, f32, f32, f32)) {
        let Some(at) = self.svg_at.as_mut() else {
            return;
        };
        // `+ 0.0` turns a negative zero into a plain one.
        let snap = |v: f32| (v * 10.0).round() / 10.0 + 0.0;
        let (cols, rows) = (f32::from(self.cols), f32::from(self.rows));
        let w = snap(w).clamp(0.2, cols);
        let h = snap(h).clamp(0.2, rows);
        at.w = w;
        at.h = h;
        at.x = snap(x).clamp(0.0, cols - w);
        at.y = snap(y).clamp(0.0, rows - h);
    }

    /// Turns the drawing a quarter clockwise.
    pub fn turn_svg(&mut self) {
        if let Some(at) = self.svg_at.as_mut() {
            at.angle = (at.angle + 90.0).rem_euclid(360.0);
        }
    }

    /// The name a new pin gets: the smallest number nobody has taken.
    pub fn next_name(&self) -> String {
        (1..)
            .map(|n: u32| n.to_string())
            .find(|n| !self.pins.iter().any(|p| &p.name == n))
            .unwrap_or_default()
    }

    /// Whether the place `(side, cell)` of the border is free for the pin `moving` (the pin that
    /// is being moved does not take its own place).
    pub fn is_free(&self, side: Side, cell: u16, moving: Option<usize>) -> bool {
        cell < side_len(side, self.cols, self.rows)
            && !self
                .pins
                .iter()
                .enumerate()
                .any(|(i, p)| Some(i) != moving && p.side == side && p.cell == cell)
    }

    /// Puts what is dragged into the place `(side, cell)`; `false` when the place is taken.
    pub fn drop_at(&mut self, drag: Drag, side: Side, cell: u16) -> bool {
        let moving = match drag {
            Drag::Move(i) => Some(i),
            Drag::New(_) => None,
        };
        if !self.is_free(side, cell, moving) {
            return false;
        }
        match drag {
            Drag::New(kind) => {
                let name = self.next_name();
                self.pins.push(GridPin {
                    side,
                    cell,
                    kind,
                    name,
                    caption: String::new(),
                });
                self.selected = Some(self.pins.len() - 1);
            }
            Drag::Move(i) => {
                if let Some(pin) = self.pins.get_mut(i) {
                    pin.side = side;
                    pin.cell = cell;
                    self.selected = Some(i);
                }
            }
        }
        true
    }

    /// Takes the pin `i` off the border.
    pub fn remove_pin(&mut self, i: usize) {
        if i < self.pins.len() {
            self.pins.remove(i);
        }
        self.selected = None;
    }

    /// Changes the size of the box; the pins that fall off it are removed.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.cols = cols.clamp(MIN_COLS, MAX_CELLS);
        self.rows = rows.clamp(MIN_ROWS, MAX_CELLS);
        let (cols, rows) = (self.cols, self.rows);
        self.pins.retain(|p| p.cell < side_len(p.side, cols, rows));
        self.selected = None;
        // The drawing stays inside the smaller box.
        if let Some(at) = self.svg_at {
            self.place_svg((at.x, at.y, at.w, at.h));
        }
    }

    /// Makes the definition from the form and checks it. `taken` are the ids of the elements that
    /// exist: a new element gets an id from its name that is not among them.
    pub fn build(&self, taken: &[String]) -> Result<ElementDef, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(tr("У элемента нет названия").to_owned());
        }
        let id = match &self.original {
            Some(id) => id.clone(),
            None => {
                let base = crab_core::ident::ident_from_name(name);
                let mut id = base.clone();
                for n in 2.. {
                    if !taken.contains(&id) {
                        break;
                    }
                    id = format!("{base}_{n}");
                }
                id
            }
        };
        let mut def = ElementDef {
            id,
            name: name.to_owned(),
            prefix: self.prefix.trim().to_owned(),
            group: String::new(),
            fields: self
                .fields
                .iter()
                .filter(|(n, _)| !n.trim().is_empty())
                .map(|(n, c)| ElementField {
                    name: n.trim().to_owned(),
                    caption: c.trim().to_owned(),
                })
                .collect(),
            groups: Vec::new(),
            svg: self.svg.clone(),
            grid: Default::default(),
            power_phases: None,
        };
        // A pin without a name stays: it has no text, and a hidden name of its own.
        let pins: Vec<GridPin> = self
            .pins
            .iter()
            .map(|p| GridPin {
                name: p.name.trim().to_owned(),
                caption: p.caption.trim().to_owned(),
                ..p.clone()
            })
            .collect();
        apply(&mut def, self.cols, self.rows, &pins);
        // The drawing's place and the frame ride on the grid of the element.
        def.grid.svg_at = self.svg_at.filter(|_| !def.svg.is_empty());
        def.grid.frameless = self.frameless;
        def.validate()?;
        if !def.svg.is_empty() {
            crab_schematic::check_svg(&def.svg)
                .map_err(|e| format!("{} {e}", tr("Рисунок SVG:")))?;
        }
        Ok(def)
    }

    /// Takes the drawing from the text of an SVG file; the error says why it does not do.
    pub fn set_svg(&mut self, text: &str) -> Result<(), String> {
        self.svg_notes = crab_schematic::check_svg(text)?;
        self.svg = text.to_owned();
        if self.svg_at.is_none() {
            // A drawing is the element itself: it starts without the frame (the flag brings it back).
            self.svg_at = Some(SvgAt::centered(self.cols, self.rows));
            self.frameless = true;
        }
        Ok(())
    }
}

/// Writes the element into `<root>/panel/<id>/element.toml`.
pub(super) fn save_element(root: &Path, def: &ElementDef) -> Result<(), String> {
    def.write(&elements_dir(root).join(&def.id))
        .map_err(|e| e.to_string())
}

/// Removes the folder of the element `id` from `<root>/panel/`; `false` when there is none.
pub(super) fn delete_element(root: &Path, id: &str) -> Result<bool, String> {
    if !crab_core::ident::is_valid_ident(id) {
        return Err(format!("id элемента «{id}» не годится"));
    }
    let dir = elements_dir(root).join(id);
    if !dir.join(crab_core::panel_element::ELEMENT_FILE).is_file() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(true)
}

/// The designations of the modules made from the element `id`.
pub(super) fn used_by(panel: &crab_core::Panel, id: &str) -> Vec<String> {
    panel
        .devices
        .iter()
        .filter(|d| d.kind == crab_core::DeviceKind::Module && d.element == id)
        .map(|d| d.designation())
        .collect()
}

/// Puts the changed element into the project: the copy the modules read is replaced, so the
/// modules on the sheets follow the change.
pub(super) fn sync_copy(panel: &mut crab_core::Panel, def: &ElementDef) {
    if let Some(copy) = panel.elements.iter_mut().find(|e| e.id == def.id) {
        *copy = def.clone();
    }
}

pub(super) fn kind_name(kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Plain => "Общий",
        GroupKind::Power => "Питание",
        GroupKind::Bus => "Шина",
        GroupKind::Inputs => "Входы",
        GroupKind::Outputs => "Выходы",
    }
}

/// The window of the form: it stays open until the element is saved or the form is closed.
pub(super) fn element_window(app: &mut crate::app::EditorApp, ctx: &eframe::egui::Context) {
    use eframe::egui;
    if let Some(device) = app.panel_view.edit_element_of.take() {
        let def = app.doc.as_ref().and_then(|doc| {
            let module = doc
                .project
                .panel
                .device(&device)
                .filter(|d| d.kind == crab_core::DeviceKind::Module)?;
            let id = &module.element;
            // The library's element is the one to change; a project without it keeps its copy.
            app.panel_view
                .elements
                .iter()
                .find(|e| &e.id == id)
                .or_else(|| doc.project.panel.element(id))
                .cloned()
        });
        if let Some(def) = def {
            app.panel_view.element_form = Some(ElementForm::from_def(&def));
        }
    }
    let Some(mut form) = app.panel_view.element_form.take() else {
        return;
    };
    let mut open = true;
    let mut save = false;
    let mut cancel = false;
    let title = if form.original.is_some() {
        tr("Изменить элемент")
    } else {
        tr("Новый элемент")
    };
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .default_width(560.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Название"));
                ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(220.0));
                ui.label(tr("Буквы обозначения"));
                ui.add(egui::TextEdit::singleline(&mut form.prefix).desired_width(40.0));
            });
            ui.separator();
            super::grid_editor::grid_editor(ui, &mut form);
            ui.separator();
            ui.strong(tr("Поля данных"));
            let mut remove = None;
            for (i, (name, caption)) in form.fields.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(name)
                            .hint_text(tr("Имя поля"))
                            .desired_width(110.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(caption)
                            .hint_text(tr("Подпись поля"))
                            .desired_width(160.0),
                    );
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                form.fields.remove(i);
            }
            if ui.button(tr("Добавить поле")).clicked() {
                form.fields.push((String::new(), String::new()));
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(tr("Рисунок SVG"));
                ui.label(if form.svg.is_empty() {
                    tr("нет")
                } else {
                    tr("есть")
                });
                if ui.button(tr("Выбрать SVG…")).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("SVG", &["svg"])
                        .pick_file()
                    {
                        let loaded = std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|text| form.set_svg(&text));
                        form.error = loaded.err().map(|e| format!("{} {e}", tr("Рисунок SVG:")));
                    }
                }
                if !form.svg.is_empty() && ui.button(tr("Убрать рисунок")).clicked() {
                    form.svg.clear();
                    form.svg_notes.clear();
                    form.svg_at = None;
                    form.frameless = false;
                }
            });
            for note in &form.svg_notes {
                ui.weak(note);
            }
            if let Some(error) = &form.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if crate::md::filled(ui, tr("Сохранить")).clicked() {
                    save = true;
                }
                if crate::md::text(ui, tr("Отмена")).clicked() {
                    cancel = true;
                }
            });
        });
    if save {
        let taken: Vec<String> = app
            .panel_view
            .elements
            .iter()
            .map(|e| e.id.clone())
            .collect();
        let saved = form.build(&taken).and_then(|def| {
            let dir = app
                .lib_dir
                .as_deref()
                .map(crab_core::user_library_dir)
                .ok_or_else(|| tr("Не найдена папка библиотеки").to_owned())?;
            save_element(&dir, &def)?;
            Ok(def)
        });
        match saved {
            Ok(def) => {
                // The palette reads the library again, the modules of the project follow the change.
                app.panel_view.elements_for = None;
                if let Some(doc) = &mut app.doc {
                    if doc.project.panel.element(&def.id).is_some() {
                        let _ = doc.edit_panel::<_, ()>(None, |p| {
                            sync_copy(p, &def);
                            Ok(())
                        });
                    }
                }
                return;
            }
            Err(message) => form.error = Some(message),
        }
    }
    if open && !cancel {
        app.panel_view.element_form = Some(form);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> ElementForm {
        let mut form = ElementForm::new();
        form.name = "Терморегулятор 2 канала".to_owned();
        for (i, name) in ["13", "14", "23", "24"].iter().enumerate() {
            assert!(form.drop_at(Drag::New(GroupKind::Plain), Side::Right, i as u16));
            form.pins.last_mut().unwrap().name = (*name).to_owned();
        }
        form.fields
            .push(("article".to_owned(), "Артикул".to_owned()));
        form.fields.push((String::new(), String::new()));
        form
    }

    #[test]
    fn the_form_builds_an_element_with_the_pins_set_on_the_grid() {
        let def = filled().build(&[]).unwrap();
        assert_eq!(def.prefix, "A");
        assert_eq!(def.groups[0].terminals, ["L", "N"]);
        assert_eq!(def.groups[0].caption, "Питание");
        assert_eq!(def.groups[1].terminals, ["13", "14", "23", "24"]);
        assert_eq!(def.groups[1].side, Side::Right);
        assert_eq!((def.grid.cols, def.grid.rows), (6, 4));
        // A blank field row is left out.
        assert_eq!(def.fields.len(), 1);
        // The id comes from the name.
        assert!(!def.id.is_empty() && crab_core::ident::is_valid_ident(&def.id));
        // The form of the element shows the same pins.
        assert_eq!(ElementForm::from_def(&def).pins.len(), 6);
    }

    #[test]
    fn a_pin_is_dropped_only_in_a_free_place_and_gets_the_next_number() {
        let mut form = ElementForm::new();
        assert!(form.drop_at(Drag::New(GroupKind::Plain), Side::Left, 0));
        assert_eq!(form.pins.last().unwrap().name, "1");
        // The place is taken, the cell is off the border.
        assert!(!form.drop_at(Drag::New(GroupKind::Plain), Side::Left, 0));
        assert!(!form.drop_at(Drag::New(GroupKind::Plain), Side::Top, 99));
        assert_eq!(form.next_name(), "2");
        // A pin moves to a free place, and may stay in its own.
        let i = form.pins.len() - 1;
        assert!(form.drop_at(Drag::Move(i), Side::Left, 0));
        assert!(form.drop_at(Drag::Move(i), Side::Bottom, 2));
        assert_eq!(form.pins[i].side, Side::Bottom);
        form.remove_pin(i);
        assert_eq!(form.pins.len(), 2);
    }

    #[test]
    fn a_pin_with_an_empty_name_stays_as_a_pin_without_a_name() {
        let mut form = filled();
        let before = form.pins.len();
        assert!(form.drop_at(Drag::New(GroupKind::Plain), Side::Bottom, 0));
        assert!(form.drop_at(Drag::New(GroupKind::Plain), Side::Bottom, 1));
        for pin in form.pins.iter_mut().rev().take(2) {
            pin.name = "  ".to_owned();
        }
        let def = form.build(&[]).unwrap();
        // Both stay, each under a hidden name of its own (they are not "named twice").
        assert_eq!(def.terminals().count(), before + 2);
        assert!(def.terminals().any(|(_, t)| t == "~B0"));
        assert!(def.terminals().any(|(_, t)| t == "~B1"));
        // The form shows them as empty again.
        let again = ElementForm::from_def(&def);
        assert_eq!(again.pins.iter().filter(|p| p.name.is_empty()).count(), 2);
    }

    #[test]
    fn a_smaller_box_drops_the_pins_that_fall_off() {
        let mut form = ElementForm::new();
        assert!(form.drop_at(Drag::New(GroupKind::Plain), Side::Top, 5));
        form.resize(4, 4);
        assert_eq!(form.pins.len(), 2);
        form.resize(1, 1);
        assert_eq!((form.cols, form.rows), (MIN_COLS, MIN_ROWS));
    }

    #[test]
    fn the_drawing_goes_into_the_element_and_a_broken_one_is_refused() {
        let mut form = filled();
        form.set_svg(r#"<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4"/></svg>"#)
            .unwrap();
        let def = form.build(&[]).unwrap();
        assert!(def.svg.contains("circle"));
        assert!(ElementForm::from_def(&def).svg_notes.is_empty());
        let mut bad = filled();
        assert!(bad.set_svg("not a drawing").is_err());
        assert!(bad.svg.is_empty());
    }

    #[test]
    fn the_drawing_is_placed_turned_and_can_lose_its_frame() {
        let mut form = filled();
        // No drawing, nothing to place.
        form.place_svg((1.0, 1.0, 2.0, 2.0));
        assert!(form.svg_at.is_none());
        form.set_svg(r#"<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4"/></svg>"#)
            .unwrap();
        // It starts in the middle of the box, a cell off its border.
        let at = form.svg_at.unwrap();
        assert_eq!((at.x, at.y, at.w, at.h), (1.0, 1.0, 4.0, 2.0));
        // Placement snaps to tenths of a cell and stays in the box.
        form.place_svg((0.74, -3.0, 20.0, 1.3));
        let at = form.svg_at.unwrap();
        assert_eq!((at.x, at.y, at.w, at.h), (0.0, 0.0, 6.0, 1.3));
        form.turn_svg();
        form.turn_svg();
        form.turn_svg();
        form.turn_svg();
        form.turn_svg();
        assert_eq!(form.svg_at.unwrap().angle, 90.0);
        form.frameless = true;
        let def = form.build(&[]).unwrap();
        assert!(def.grid.frameless);
        assert_eq!(def.grid.svg_at.unwrap().angle, 90.0);
        // The same form again from the element, and a smaller box keeps the drawing inside.
        let mut again = ElementForm::from_def(&def);
        assert!(again.frameless && again.svg_at.is_some());
        again.resize(3, 2);
        let at = again.svg_at.unwrap();
        assert!(at.x + at.w <= 3.0 && at.y + at.h <= 2.0);
        // Without the drawing the place goes too.
        again.svg.clear();
        assert!(again.build(&[]).unwrap().grid.svg_at.is_none());
    }

    #[test]
    fn a_new_element_does_not_take_the_id_of_another() {
        let first = filled().build(&[]).unwrap();
        let second = filled().build(std::slice::from_ref(&first.id)).unwrap();
        assert_ne!(first.id, second.id);
        // An element being changed keeps its id.
        let mut again = ElementForm::from_def(&first);
        again.name = "Другое название".to_owned();
        assert_eq!(
            again.build(std::slice::from_ref(&first.id)).unwrap().id,
            first.id
        );
    }

    #[test]
    fn the_form_says_what_is_wrong() {
        let mut form = filled();
        form.name = "  ".to_owned();
        assert!(form.build(&[]).is_err());
        let mut form = filled();
        form.prefix = "a1".to_owned();
        assert!(form.build(&[]).unwrap_err().contains("префикс"));
        let mut form = filled();
        form.pins.last_mut().unwrap().name = "13".to_owned();
        assert!(form.build(&[]).unwrap_err().contains("дважды"));
        let mut form = filled();
        form.pins.clear();
        assert!(form.build(&[]).is_err());
    }

    #[test]
    fn an_element_is_saved_changed_and_deleted_in_the_library() {
        let root = std::env::temp_dir().join(format!("crab-form-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let def = filled().build(&[]).unwrap();
        save_element(&root, &def).unwrap();
        let (found, problems) = crab_core::panel_element::load_elements(&root);
        assert_eq!(
            (found.as_slice(), problems.len()),
            (std::slice::from_ref(&def), 0)
        );
        // Saving again with the same id changes it in place.
        let mut changed = def.clone();
        changed.name = "Новое".to_owned();
        save_element(&root, &changed).unwrap();
        assert_eq!(
            crab_core::panel_element::load_elements(&root).0[0].name,
            "Новое"
        );
        assert_eq!(delete_element(&root, &def.id), Ok(true));
        assert_eq!(delete_element(&root, &def.id), Ok(false));
        assert!(delete_element(&root, "../x").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_changed_element_reaches_the_modules_of_the_project() {
        let def = filled().build(&[]).unwrap();
        let mut panel = crab_core::Panel {
            elements: vec![def.clone()],
            ..Default::default()
        };
        let mut module =
            super::super::tree::new_device("A1".to_owned(), crab_core::DeviceKind::Module);
        module.element = def.id.clone();
        panel.devices.push(module);
        assert_eq!(used_by(&panel, &def.id), ["-A1"]);
        assert!(used_by(&panel, "other").is_empty());
        let mut changed = def.clone();
        changed.name = "Новое".to_owned();
        sync_copy(&mut panel, &changed);
        assert_eq!(panel.element(&def.id).unwrap().name, "Новое");
        // An element the project does not hold is not added by a change.
        let mut stranger = def.clone();
        stranger.id = "stranger".to_owned();
        sync_copy(&mut panel, &stranger);
        assert!(panel.element("stranger").is_none());
    }
}
