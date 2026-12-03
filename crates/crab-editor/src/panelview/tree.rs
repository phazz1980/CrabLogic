//! Device tree and element palette for the «Щит» mode.

use crab_core::{ContactForm, Device, DeviceKind, SheetId};
use crab_schematic::edit::{self, PaletteEntry};
use eframe::egui::{self, Color32, Ui, Vec2};

use super::canvas::{draw_ops, View};
use super::properties::{aux_row, can_have_contacts, coil_row, supply_name};
use super::{is_about, refresh, DevicePayload, PalettePayload, TextPayload, GROUPS};
use crate::app::EditorApp;
use crate::i18n::tr;
use crate::panels::{group, row_label, Level};

pub(super) use crab_schematic::edit::named_by_sheet;
#[cfg(test)]
pub(super) use crab_schematic::edit::new_device;

pub(super) enum Action {
    Select(String),
    /// The coil of a contactor or a relay.
    SelectCoil(String),
    /// A palette entry clicked: its device is made without a place on a sheet.
    Add(PalettePayload),
    /// An auxiliary contact for the device.
    AddAux(String),
    /// A temperature sensor of a motor.
    AddThermistor(String),
    Remove(String),
    Find(String, Place),
    /// Designations with the number of the sheet for all devices but the terminal blocks.
    SheetNames,
    /// The form of a new element of the user.
    NewElement,
    /// The form of the element (index in the palette) for a change.
    EditElement(usize),
    /// Deletes the element (index in the palette) from the library.
    DeleteElement(usize),
}

/// Which drawing of a device to look for.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// The contacts or the symbol of the power sheets.
    Power,
    /// The coil, the sensor or the button of the control sheets.
    Control,
}

/// The tree of the devices (left panel).
pub fn tree(app: &mut EditorApp, ui: &mut Ui) {
    refresh(app);
    refresh_elements(app);
    super::element_form::element_window(app, ui.ctx());
    let Some(doc) = &app.doc else {
        ui.weak(tr("Проект не открыт"));
        return;
    };
    let panel = &doc.project.panel;
    let layout = &doc.project.panel_layout;
    let report = app.panel_view.cache.as_ref().map(|c| &c.report);
    let selected = app.panel_view.selected.clone();
    let coil_selected = app.panel_view.coil;
    let action = std::cell::RefCell::new(None::<Action>);

    crate::md::section(ui, |ui| {
        palette(
            ui,
            panel.supply,
            (&app.panel_view.elements, &app.panel_view.element_previews),
            &action,
        )
    });

    for (title, kinds) in GROUPS {
        // New devices come from the palette above; the groups list what the panel has.
        let tools = |_: &mut Ui| {};
        let body = |ui: &mut Ui| {
            for device in panel.devices.iter().filter(|d| kinds.contains(&d.kind)) {
                let problem = report.is_some_and(|r| {
                    r.diagnostics
                        .iter()
                        .any(|d| is_about(&d.message, &device.id))
                });
                let warn = problem.then(|| ui.visuals().warn_fg_color);
                let caption = if device.rating.is_empty() {
                    device.designation()
                } else {
                    format!("{}  {}", device.designation(), device.rating)
                };
                // The row can be dragged onto a control sheet.
                let resp = ui
                    .dnd_drag_source(
                        ui.make_persistent_id(("panel_device", &device.id)),
                        DevicePayload(device.id.clone()),
                        |ui| {
                            crate::md::row(
                                ui,
                                selected.as_deref() == Some(device.id.as_str()),
                                row_label(ui, caption, warn, None),
                            )
                        },
                    )
                    .inner;
                if resp.clicked() {
                    *action.borrow_mut() = Some(Action::Select(device.id.clone()));
                }
                if resp.double_clicked() {
                    *action.borrow_mut() = Some(Action::Select(device.id.clone()));
                }
                resp.context_menu(|ui| {
                    if device.kind == DeviceKind::Motor {
                        if ui.button(tr("Добавить датчик температуры")).clicked()
                        {
                            *action.borrow_mut() = Some(Action::AddThermistor(device.id.clone()));
                            ui.close();
                        }
                        ui.separator();
                    }
                    if can_have_contacts(device.kind) {
                        if ui.button(tr("Добавить доп. контакт")).clicked() {
                            *action.borrow_mut() = Some(Action::AddAux(device.id.clone()));
                            ui.close();
                        }
                        ui.separator();
                    }
                    let both = matches!(device.kind, DeviceKind::Contactor | DeviceKind::Relay);
                    if both {
                        if ui.button(tr("Найти контакты на листе")).clicked() {
                            *action.borrow_mut() =
                                Some(Action::Find(device.id.clone(), Place::Power));
                            ui.close();
                        }
                        if ui.button(tr("Найти катушку на листе")).clicked() {
                            *action.borrow_mut() =
                                Some(Action::Find(device.id.clone(), Place::Control));
                            ui.close();
                        }
                    } else if ui.button(tr("Найти на листе")).clicked() {
                        let place = match device.kind {
                            DeviceKind::Sensor | DeviceKind::Button => Place::Control,
                            _ => Place::Power,
                        };
                        *action.borrow_mut() = Some(Action::Find(device.id.clone(), place));
                        ui.close();
                    }
                    if ui.button(tr("Свойства…")).clicked() {
                        *action.borrow_mut() = Some(Action::Select(device.id.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Удалить из проекта")).clicked() {
                        *action.borrow_mut() = Some(Action::Remove(device.id.clone()));
                        ui.close();
                    }
                });
                // The coil of a contactor or a relay stands under it, then the auxiliary contacts.
                if matches!(device.kind, DeviceKind::Contactor | DeviceKind::Relay) {
                    coil_row(
                        ui,
                        device,
                        selected.as_deref() == Some(device.id.as_str()) && coil_selected,
                        &action,
                    );
                }
                for contact in panel.aux_of(&device.id) {
                    aux_row(ui, panel, layout, contact, &selected, report, &action);
                }
            }
        };
        crate::md::section(ui, |ui| {
            group(
                ui,
                ("panel_group", title),
                tr(title),
                Level::Sub,
                tools,
                body,
            )
        });
    }
    // Contacts whose device is gone are still listed, so that they can be removed.
    let orphans: Vec<&Device> = panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Aux && (d.of.is_empty() || panel.device(&d.of).is_none()))
        .collect();
    if !orphans.is_empty() {
        crate::md::section(ui, |ui| {
            group(
                ui,
                ("panel_group", "orphans"),
                tr("Контакты без катушки"),
                Level::Sub,
                |_| {},
                |ui| {
                    for contact in &orphans {
                        aux_row(ui, panel, layout, contact, &selected, report, &action);
                    }
                },
            )
        });
    }

    apply(app, action.into_inner());
}

/// The supply of the panel and the designations by sheets (the properties of the schema).
pub(super) fn supply_settings(app: &mut EditorApp, ui: &mut Ui) {
    let Some(doc) = &app.doc else {
        return;
    };
    let panel = &doc.project.panel;
    let mut supply = panel.supply;
    let mut names = false;
    ui.horizontal(|ui| {
        ui.label(tr("Питание щита"));
        egui::ComboBox::from_id_salt("panel_supply")
            .selected_text(supply_name(supply))
            .show_ui(ui, |ui| {
                for s in [
                    crab_core::Supply::Dc24,
                    crab_core::Supply::Ac230,
                    crab_core::Supply::Ac400,
                ] {
                    ui.selectable_value(&mut supply, s, supply_name(s));
                }
            });
    });
    // Designations of this kind (`K17.1`) that no longer match the sheet their device is on.
    let stale = app
        .panel_view
        .cache
        .as_ref()
        .and_then(|c| c.document.as_ref().ok())
        .map_or(0, |d| {
            crab_schematic::sheet_designations(d, panel)
                .iter()
                .filter(|(old, new)| old != new && is_sheet_designation(old))
                .count()
        });
    if stale > 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("{} {stale}", tr("Обозначения не совпадают с листами:")),
        );
    }
    if crate::md::tonal(ui, tr("Обозначения по листам"))
        .on_hover_text(tr(
            "Дать устройствам (кроме клеммников) обозначения с номером листа: K17.1, Q2.1...",
        ))
        .clicked()
    {
        names = true;
    }
    if supply != panel.supply {
        if let Some(doc) = &mut app.doc {
            let _ = doc.edit_panel::<(), ()>(Some("supply".into()), |p| {
                p.supply = supply;
                Ok(())
            });
        }
    }
    if names {
        apply(app, Some(Action::SheetNames));
    }
}

/// The entry of the shared palette a payload of the editor stands for (the names are not needed to
/// make the device).
fn entry_of(payload: PalettePayload) -> PaletteEntry {
    PaletteEntry {
        id: String::new(),
        name: String::new(),
        group: "",
        kind: payload.kind,
        part: payload.part,
        element: payload.element,
    }
}

/// Makes the device of a palette entry dropped on the drawing sheet `on` (document number
/// `number`, when known) at `at` and puts it there. Returns the designation.
pub(super) fn drop_new(
    project: &mut crab_core::Project,
    elements: &[crab_core::panel_element::ElementDef],
    payload: PalettePayload,
    on: SheetId,
    number: Option<usize>,
    at: (f32, f32),
) -> String {
    edit::drop_new(project, elements, &entry_of(payload), on, number, at)
}

/// The palette: every kind of device with the picture of its symbol, in the groups of the tree. The
/// entries and their order are shared with the web editor (`crab_schematic::edit::palette`). An
/// entry is dragged onto a sheet (the device is made there) or clicked (the device is made and waits
/// in the tree for its place).
fn palette(
    ui: &mut Ui,
    supply: crab_core::Supply,
    (elements, previews): (
        &[crab_core::panel_element::ElementDef],
        &[crab_schematic::Preview],
    ),
    action: &std::cell::RefCell<Option<Action>>,
) {
    egui::CollapsingHeader::new(tr("Элементы"))
        .id_salt("panel_palette")
        .default_open(false)
        .show(ui, |ui| {
            for (title, entries) in edit::palette(elements) {
                if title == edit::MODULES_GROUP {
                    palette_elements(ui, title, (elements, previews), action);
                    continue;
                }
                // Each group folds by its title.
                egui::CollapsingHeader::new(tr(title))
                    .id_salt(("panel_palette_group", title))
                    .default_open(true)
                    .show(ui, |ui| {
                        for entry in entries {
                            ui.horizontal(|ui| {
                                let payload = PalettePayload {
                                    kind: entry.kind,
                                    part: entry.part,
                                    element: None,
                                };
                                let resp = ui
                                    .dnd_drag_source(
                                        ui.make_persistent_id((
                                            "panel_palette",
                                            format!("{:?}", entry.kind),
                                            entry.part,
                                        )),
                                        payload,
                                        |ui| {
                                            crate::md::item_card(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    preview_image(
                                                        ui, entry.kind, entry.part, supply,
                                                    );
                                                    ui.label(tr(&entry.name));
                                                });
                                            });
                                        },
                                    )
                                    .response;
                                if resp.clicked() {
                                    *action.borrow_mut() = Some(Action::Add(payload));
                                }
                                resp.on_hover_text(tr("Перетащите на лист"));
                            });
                        }
                    });
            }
            // Not a device: a free text on the sheet (`specs/panel-text`).
            egui::CollapsingHeader::new(tr("Оформление"))
                .id_salt(("panel_palette_group", "Оформление"))
                .default_open(true)
                .show(ui, |ui| {
                    let resp = ui
                        .dnd_drag_source(
                            ui.make_persistent_id("panel_palette_text"),
                            TextPayload,
                            |ui| {
                                crate::md::item_card(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        crate::blockicon::show(ui, "text_const", "", 20.0);
                                        ui.label(tr("Текст"));
                                    });
                                });
                            },
                        )
                        .response;
                    resp.on_hover_text(tr(
                        "Перетащите на лист: надпись в несколько строк, правится справа",
                    ));
                });
        });
}

/// Reads the elements of the user again when the library folder changed (or was found).
fn refresh_elements(app: &mut EditorApp) {
    if app.panel_view.elements_for == app.lib_dir {
        return;
    }
    app.panel_view.elements_for = app.lib_dir.clone();
    app.panel_view.elements.clear();
    app.panel_view.element_previews.clear();
    let Some(dir) = app.lib_dir.clone() else {
        return;
    };
    // The elements of the user come first and hide a built-in one with the same id.
    for root in [crab_core::user_library_dir(&dir), dir.clone()] {
        let (found, _) = crab_core::panel_element::load_elements(&root);
        for element in found {
            if !app.panel_view.elements.iter().any(|e| e.id == element.id) {
                app.panel_view.elements.push(element);
            }
        }
    }
    app.panel_view.element_previews = app
        .panel_view
        .elements
        .iter()
        .map(crab_schematic::element_preview)
        .collect();
}

/// The group of the palette with the elements of the user: each with the picture of its box.
fn palette_elements(
    ui: &mut Ui,
    title: &str,
    (elements, previews): (
        &[crab_core::panel_element::ElementDef],
        &[crab_schematic::Preview],
    ),
    action: &std::cell::RefCell<Option<Action>>,
) {
    egui::CollapsingHeader::new(tr(title))
        .id_salt(("panel_palette_group", title))
        .default_open(true)
        .show(ui, |ui| {
            if crate::md::button(
                ui,
                crate::md::Kind::Text,
                Some(crate::icons::Icon::Add),
                tr("Новый элемент"),
                true,
            )
            .clicked()
            {
                *action.borrow_mut() = Some(Action::NewElement);
            }
            if elements.is_empty() {
                ui.weak(tr("Элементов пока нет"));
            }
            let pending_id = ui.make_persistent_id("palette_element_pending");
            if let Some((i, since)) = ui.data(|d| d.get_temp::<(usize, f64)>(pending_id)) {
                if ui.input(|i| i.time) - since > 0.4 {
                    ui.data_mut(|d| d.remove_temp::<(usize, f64)>(pending_id));
                    *action.borrow_mut() = Some(Action::Add(PalettePayload {
                        kind: DeviceKind::Module,
                        part: crab_schematic::PalettePart::Whole,
                        element: Some(i),
                    }));
                } else {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
            for (i, element) in elements.iter().enumerate() {
                let payload = PalettePayload {
                    kind: DeviceKind::Module,
                    part: crab_schematic::PalettePart::Whole,
                    element: Some(i),
                };
                let resp = ui
                    .dnd_drag_source(
                        ui.make_persistent_id(("panel_palette_element", &element.id)),
                        payload,
                        |ui| {
                            crate::md::item_card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if let Some(preview) = previews.get(i) {
                                        preview_box(ui, preview);
                                    }
                                    ui.label(&element.name);
                                });
                            });
                        },
                    )
                    .response;
                // A click adds the module, a double click opens the element: the click waits a
                // moment to see whether it is the first of two.
                if resp.double_clicked() {
                    ui.data_mut(|d| d.remove_temp::<(usize, f64)>(pending_id));
                    *action.borrow_mut() = Some(Action::EditElement(i));
                } else if resp.clicked() {
                    let now = ui.input(|i| i.time);
                    ui.data_mut(|d| d.insert_temp(pending_id, (i, now)));
                }
                resp.clone()
                    .on_hover_text(tr("Перетащите на лист, двойной щелчок — изменить"));
                resp.context_menu(|ui| {
                    if ui.button(tr("Изменить элемент…")).clicked() {
                        *action.borrow_mut() = Some(Action::EditElement(i));
                        ui.close();
                    }
                    if ui.button(tr("Удалить элемент")).clicked() {
                        *action.borrow_mut() = Some(Action::DeleteElement(i));
                        ui.close();
                    }
                });
            }
        });
}

/// The picture of a palette entry: its symbol, fitted into a small box.
fn preview_image(
    ui: &mut Ui,
    kind: DeviceKind,
    part: crab_schematic::PalettePart,
    supply: crab_core::Supply,
) {
    thread_local! {
        // The pictures do not change while the program runs: made once per entry and supply.
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, crab_schematic::Preview>> =
            Default::default();
    }
    let key = format!("{kind:?}/{part:?}/{supply:?}");
    let pv = CACHE.with(|c| {
        c.borrow_mut()
            .entry(key)
            .or_insert_with(|| crab_schematic::preview(kind, part, supply))
            .clone()
    });
    preview_box(ui, &pv);
}

/// A picture fitted into the small box of the palette.
fn preview_box(ui: &mut Ui, pv: &crab_schematic::Preview) {
    let size = Vec2::new(44.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let (w, h) = (pv.max.0 - pv.min.0, pv.max.1 - pv.min.1);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let scale = ((size.x - 4.0) / w).min((size.y - 4.0) / h);
    let used = Vec2::new(w, h) * scale;
    let origin = rect.min + (size - used) / 2.0 - Vec2::new(pv.min.0, pv.min.1) * scale;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, Color32::WHITE);
    draw_ops(&painter, &View { origin, scale }, &pv.ops);
}

/// Whether `id` is a designation with a sheet number, `K17.1`: a letter, the sheet, a point, the
/// number.
pub(super) fn is_sheet_designation(id: &str) -> bool {
    let mut chars = id.chars();
    let letter = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    let rest = chars.as_str();
    letter
        && rest.split_once('.').is_some_and(|(sheet, n)| {
            [sheet, n]
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// The designation a coil is offered when it is put on the drawing sheet `sheet` (document number):
/// a coil named by its sheet (`K3.1`) that is on another sheet gets the next free one of `sheet`
/// (`K5.1`). `None`: the designation is not named by a sheet (`K_1`, `K3`), or the coil stays on
/// its sheet.
pub(super) fn sheet_name_offer(
    id: &str,
    _kind: DeviceKind,
    panel: &crab_core::Panel,
    sheet: usize,
) -> Option<String> {
    if !is_sheet_designation(id) {
        return None;
    }
    let (own, _) = id.get(1..)?.split_once('.')?;
    if own.parse::<usize>().ok()? == sheet {
        return None;
    }
    // The letters stay those of the designation (a module has those of its element).
    let letters: String = id.chars().take_while(char::is_ascii_uppercase).collect();
    Some(panel.next_sheet_id_with(&letters, sheet))
}

/// Deletes the element of the palette from the library of the user, unless a module of the project
/// is made from it or it is not the own one of the user (the built-in library is not changed).
fn delete_element_action(app: &mut EditorApp, i: usize) {
    use super::element_form::{delete_element, used_by};
    let Some(element) = app.panel_view.elements.get(i).cloned() else {
        return;
    };
    if let Some(doc) = &app.doc {
        let used = used_by(&doc.project.panel, &element.id);
        if !used.is_empty() {
            app.panel_view.problem = Some(format!(
                "{} {}",
                tr("Элемент используется, сначала уберите модули:"),
                used.join(", ")
            ));
            return;
        }
    }
    let Some(dir) = app.lib_dir.as_deref().map(crab_core::user_library_dir) else {
        return;
    };
    match delete_element(&dir, &element.id) {
        Ok(true) => {
            app.panel_view.elements_for = None;
            app.panel_view.problem = None;
        }
        Ok(false) => {
            app.panel_view.problem =
                Some(tr("Элемент встроенной библиотеки не удаляется").to_owned());
        }
        Err(message) => app.panel_view.problem = Some(message),
    }
}

pub(super) fn apply(app: &mut EditorApp, action: Option<Action>) {
    let Some(action) = action else {
        return;
    };
    match action {
        Action::SelectCoil(id) => {
            app.panel_view.selected = Some(id);
            app.panel_view.coil = true;
            app.panel_view.label = None;
            app.panel_view.rename = None;
            app.panel_view.problem = None;
            app.right_open_for_panel();
        }
        Action::Select(id) => {
            app.panel_view.coil = false;
            app.panel_view.selected = Some(id);
            app.panel_view.rename = None;
            app.panel_view.problem = None;
            app.right_open_for_panel();
        }
        Action::NewElement => {
            app.panel_view.element_form = Some(super::element_form::ElementForm::new());
        }
        Action::EditElement(i) => {
            if let Some(element) = app.panel_view.elements.get(i) {
                app.panel_view.element_form =
                    Some(super::element_form::ElementForm::from_def(element));
            }
        }
        Action::DeleteElement(i) => delete_element_action(app, i),
        Action::Add(payload) => {
            let elements = app.panel_view.elements.clone();
            let Some(doc) = &mut app.doc else {
                return;
            };
            if payload.kind == DeviceKind::Module
                && payload.element.and_then(|i| elements.get(i)).is_none()
            {
                return;
            }
            // A supply line has no place of its own: it is put on the output of a device on a sheet.
            if payload.kind == DeviceKind::Line {
                app.panel_view.problem =
                    Some(tr("Линию питания бросают на аппарат на листе").to_owned());
                return;
            }
            let id = doc
                .edit_panel::<_, ()>(None, |p| {
                    Ok(edit::new_entry(p, &elements, &entry_of(payload), None).0)
                })
                .unwrap_or_default();
            app.panel_view.coil = payload.part == crab_schematic::PalettePart::Coil;
            app.panel_view.selected = Some(id);
            app.panel_view.rename = None;
            app.panel_view.problem = None;
            app.right_open_for_panel();
        }
        Action::AddThermistor(of) => {
            let Some(doc) = &mut app.doc else {
                return;
            };
            let id = doc
                .edit_panel::<_, ()>(None, |p| {
                    let id = p.next_id(DeviceKind::Sensor);
                    p.devices.push(Device {
                        id: id.clone(),
                        kind: DeviceKind::Sensor,
                        via: String::new(),
                        no_pe: false,
                        names: Vec::new(),
                        main: false,
                        element: String::new(),
                        data: Default::default(),
                        rating: String::new(),
                        part: String::new(),
                        comment: String::new(),
                        bind: String::new(),
                        load: String::new(),
                        poles: None,
                        of,
                        form: ContactForm::default(),
                        pins: String::new(),
                        from: String::new(),
                        free: false,
                        series: String::new(),
                        conductors: Vec::new(),
                    });
                    Ok(id)
                })
                .unwrap_or_default();
            app.panel_view.selected = Some(id);
            app.panel_view.rename = None;
            app.panel_view.problem = None;
            app.right_open_for_panel();
        }
        Action::AddAux(of) => {
            let Some(doc) = &mut app.doc else {
                return;
            };
            let id = doc
                .edit_panel::<_, ()>(None, |p| {
                    let id = p.next_aux_id(&of);
                    p.devices.push(Device {
                        id: id.clone(),
                        kind: DeviceKind::Aux,
                        via: String::new(),
                        no_pe: false,
                        names: Vec::new(),
                        main: false,
                        element: String::new(),
                        data: Default::default(),
                        rating: String::new(),
                        part: String::new(),
                        comment: String::new(),
                        bind: String::new(),
                        load: String::new(),
                        poles: None,
                        of,
                        form: ContactForm::default(),
                        pins: String::new(),
                        from: String::new(),
                        free: false,
                        series: String::new(),
                        conductors: Vec::new(),
                    });
                    Ok(id)
                })
                .unwrap_or_default();
            app.panel_view.selected = Some(id);
            app.panel_view.rename = None;
            app.panel_view.problem = None;
            app.right_open_for_panel();
        }
        Action::Remove(id) => {
            let Some(doc) = &mut app.doc else {
                return;
            };
            let _ = doc.edit_panel::<(), ()>(None, |p| {
                p.remove(&id);
                Ok(())
            });
            if app.panel_view.selected.as_deref() == Some(id.as_str()) {
                app.panel_view.selected = None;
            }
        }
        Action::SheetNames => {
            refresh(app);
            let Some(Ok(document)) = app.panel_view.cache.as_ref().map(|c| c.document.as_ref())
            else {
                return;
            };
            let Some(doc) = &mut app.doc else {
                return;
            };
            let names = crab_schematic::sheet_designations(document, &doc.project.panel);
            match doc.edit_panel_project(None, |p| crab_core::rename_devices(p, &names)) {
                Ok(()) => {
                    app.panel_view.selected = None;
                    app.panel_view.problem = None;
                }
                Err(message) => app.panel_view.problem = Some(message),
            }
        }
        Action::Find(id, place) => {
            app.panel_view.selected = Some(id.clone());
            find(app, &id, place);
        }
    }
}

/// Shows the drawing of the device: the sheet, a mark on its zone, the view brought to it.
pub(super) fn find(app: &mut EditorApp, id: &str, place: Place) {
    refresh(app);
    let Some(Ok(document)) = app.panel_view.cache.as_ref().map(|c| c.document.as_ref()) else {
        return;
    };
    let at = match place {
        Place::Power => document.power_at.get(id),
        Place::Control => document.coil_at.get(id),
    };
    let Some(at) = at else {
        return;
    };
    let (sheet, zone) = (at.sheet.saturating_sub(1), at.zone.clone());
    let centre = document
        .zone_rect(&zone)
        .map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0));
    app.panel_view.sheet = sheet;
    app.panel_view.highlight = Some((sheet, zone));
    app.panel_view.focus = centre;
}
