//! Edits of the panel made with the mouse, shared by the editors: the palette of the devices, the
//! drop of an entry on a sheet, the moves of the layout and the deletion of a wire. The editors
//! only translate their gestures into these calls; the names and the designations come from here.

use crab_core::panel_element::ElementDef;
use crab_core::{
    split_part, symbol_key, DeviceKind, Library, Panel, PanelLayout, Project, SheetId,
};

use crate::hit::symbol_at;
use crate::tables::device_kind_name;
use crate::{Document, Format, ItemKind, Lang, PalettePart, Sheet, Xrefs};

/// The group of the palette that holds the modules (the elements of the user and the built-in ones).
pub const MODULES_GROUP: &str = "Модули";

/// Groups of the device palette: the Russian title and the kinds in it.
pub const PALETTE_GROUPS: [(&str, &[DeviceKind]); 7] = [
    (
        "Питание",
        &[DeviceKind::Feed, DeviceKind::Psu, DeviceKind::Line],
    ),
    (
        "Защита",
        &[
            DeviceKind::Breaker,
            DeviceKind::Rcd,
            DeviceKind::Fuse,
            DeviceKind::Switch,
            DeviceKind::Earth,
        ],
    ),
    ("Реле", &[DeviceKind::Relay, DeviceKind::Contactor]),
    ("Нагрузки", &[DeviceKind::Motor, DeviceKind::Load]),
    ("Клеммы", &[DeviceKind::Terminal]),
    (
        "Датчики и кнопки",
        &[DeviceKind::Sensor, DeviceKind::Button],
    ),
    // The modules come from the elements the user made, not from a kind of the list.
    (MODULES_GROUP, &[DeviceKind::Module]),
];

/// An entry of the palette: a device of a kind (or one part of it), or a module made from an
/// element.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteEntry {
    /// `breaker/whole`, `relay/coil`, `module/<element id>`.
    pub id: String,
    /// The name in Russian (the editor translates it).
    pub name: String,
    /// The group of the palette, the Russian title.
    pub group: &'static str,
    pub kind: DeviceKind,
    pub part: PalettePart,
    /// For a module: its index in the elements the palette was made from.
    pub element: Option<usize>,
}

/// The parts of a kind the palette shows, with their Russian names: a contactor is the device and
/// its coil; a relay is a coil and its contacts (`specs/panel-palette`).
pub fn kind_parts(kind: DeviceKind) -> Vec<(PalettePart, &'static str)> {
    use PalettePart::{Coil, Contact, Whole};
    match kind {
        DeviceKind::Contactor => vec![(Whole, "Контактор")],
        DeviceKind::Relay => vec![(Coil, "Катушка"), (Contact, "Контакт")],
        _ => vec![(Whole, device_kind_name(kind, Lang::Ru))],
    }
}

/// The palette: the groups in their order, each with its entries. A relay's group reads: coil,
/// contactor (power contacts), contact. `elements` are the elements the modules are made from (the
/// user's, the built-in ones and the copies kept in the project); an entry refers to one by index.
pub fn palette(elements: &[ElementDef]) -> Vec<(&'static str, Vec<PaletteEntry>)> {
    PALETTE_GROUPS
        .iter()
        .map(|&(title, kinds)| {
            let entries = if kinds.contains(&DeviceKind::Module) {
                elements
                    .iter()
                    .enumerate()
                    .map(|(i, element)| PaletteEntry {
                        id: format!("module/{}", element.id),
                        name: element.name.clone(),
                        group: title,
                        kind: DeviceKind::Module,
                        part: PalettePart::Whole,
                        element: Some(i),
                    })
                    .collect()
            } else {
                let mut list: Vec<PaletteEntry> = kinds
                    .iter()
                    .flat_map(|&kind| {
                        kind_parts(kind)
                            .into_iter()
                            .map(move |(part, name)| PaletteEntry {
                                id: format!("{}/{}", kind_code(kind), part_code(part)),
                                name: name.to_owned(),
                                group: title,
                                kind,
                                part,
                                element: None,
                            })
                    })
                    .collect();
                if kinds.contains(&DeviceKind::Relay) {
                    list.sort_by_key(|e| match (e.kind, e.part) {
                        (_, PalettePart::Coil) => 0,
                        (DeviceKind::Contactor, _) => 1,
                        _ => 2,
                    });
                }
                list
            };
            (title, entries)
        })
        .collect()
}

/// The code of a kind in the palette ids (`breaker`).
fn kind_code(kind: DeviceKind) -> String {
    format!("{kind:?}").to_lowercase()
}

/// The code of a part in the palette ids (`coil`).
fn part_code(part: PalettePart) -> &'static str {
    match part {
        PalettePart::Whole => "whole",
        PalettePart::Coil => "coil",
        PalettePart::Contact => "contact",
    }
}

/// A new device of `kind`, not connected yet.
pub fn new_device(id: String, kind: DeviceKind) -> crab_core::Device {
    crab_core::Device {
        id,
        kind,
        rating: String::new(),
        part: String::new(),
        comment: String::new(),
        bind: String::new(),
        load: String::new(),
        poles: None,
        of: String::new(),
        form: crab_core::ContactForm::default(),
        pins: String::new(),
        from: String::new(),
        // Nothing feeds a new device until the user says where it is connected.
        free: !matches!(
            kind,
            DeviceKind::Feed | DeviceKind::Aux | DeviceKind::Sensor | DeviceKind::Button
        ),
        series: String::new(),
        via: String::new(),
        no_pe: false,
        names: Vec::new(),
        main: false,
        element: String::new(),
        data: Default::default(),
        conductors: Vec::new(),
    }
}

/// Whether a device put on a sheet is named by it like a coil.
pub fn named_by_sheet(kind: DeviceKind) -> bool {
    matches!(
        kind,
        DeviceKind::Motor
            | DeviceKind::Switch
            | DeviceKind::Rcd
            | DeviceKind::Fuse
            | DeviceKind::Breaker
            | DeviceKind::Module
    )
}

/// Makes the device of a palette entry: a coil is named by the drawing sheet `number` it is put
/// on (`K3.1`, in the order the coils are put; without a sheet like any device), a contact of a
/// relay comes without its coil (`K_1`; the coil is chosen in its properties). Returns the
/// designation and the layout key the entry is put under (`K3.1/coil` for a coil).
pub fn new_entry(
    panel: &mut Panel,
    elements: &[ElementDef],
    entry: &PaletteEntry,
    number: Option<usize>,
) -> (String, String) {
    use PalettePart::{Coil, Contact, Whole};
    // A module: the copy of its element goes into the project, the device gets the next
    // designation of the letters of the element.
    if let (DeviceKind::Module, Some(element)) =
        (entry.kind, entry.element.and_then(|i| elements.get(i)))
    {
        if panel.element(&element.id).is_none() {
            panel.elements.push(element.clone());
        }
        // Put on a sheet, a module is named by it like a coil (`A3.1`).
        let id = match number {
            Some(n) => panel.next_sheet_id_with(&element.prefix, n),
            None => panel.next_module_id(&element.prefix),
        };
        let mut device = new_device(id.clone(), DeviceKind::Module);
        device.element = element.id.clone();
        panel.devices.push(device);
        return (id.clone(), id);
    }
    let (id, kind, key) = match entry.part {
        Coil => {
            let id = number.map_or_else(
                || panel.next_id(entry.kind),
                |n| panel.next_sheet_id(entry.kind, n),
            );
            let key = crab_core::part_key(&id, crab_core::COIL);
            (id, entry.kind, key)
        }
        Contact => {
            let id = panel.next_aux_id(&DeviceKind::Relay.letter().to_string());
            (id.clone(), DeviceKind::Aux, id)
        }
        Whole => {
            // A motor, a breaker, a disconnector, a residual-current device and fuses are named by
            // their sheet like a coil (`M3.1`, `Q3.1`, `F3.1`). An earth symbol is named `PE1`, `PE2`…
            let id = match (entry.kind, number) {
                (DeviceKind::Earth, _) => panel.next_module_id("PE"),
                (kind, Some(n)) if named_by_sheet(kind) => panel.next_sheet_id(kind, n),
                _ => panel.next_id(entry.kind),
            };
            (id.clone(), entry.kind, id)
        }
    };
    panel.devices.push(new_device(id.clone(), kind));
    (id, key)
}

/// Makes the device of a palette entry dropped on the drawing sheet `sheet` (document number
/// `number`, when known) at `at` and puts it there. Returns the designation. A module of an element
/// that `elements` does not hold is not made: the designation is empty.
pub fn drop_new(
    project: &mut Project,
    elements: &[ElementDef],
    entry: &PaletteEntry,
    sheet: SheetId,
    number: Option<usize>,
    at: (f32, f32),
) -> String {
    // A module of an element the palette does not know is not made.
    if entry.kind == DeviceKind::Module && entry.element.and_then(|i| elements.get(i)).is_none() {
        return String::new();
    }
    let (id, key) = new_entry(&mut project.panel, elements, entry, number);
    project.panel_layout.place(&key, sheet, at.0, at.1);
    id
}

/// Where a palette entry or a device dropped on the sheet `index` of the document is put: the sheet
/// it is on, its document number, and the place. A title or a table sheet has no drawing: the entry
/// goes on the first control sheet, at a fixed place there.
pub fn drop_target(
    document: &Document,
    index: usize,
    at: (f32, f32),
) -> (SheetId, Option<usize>, (f32, f32)) {
    match document.sheets.get(index).and_then(|s| s.id) {
        Some(id) => (id, Some(index + 1), at),
        None => {
            let number = document
                .sheets
                .iter()
                .position(|s| s.id == Some(SheetId::Control(0)))
                .map(|i| i + 1);
            (SheetId::Control(0), number, (80.0, 400.0))
        }
    }
}

/// Drops a palette entry on the sheet `index` of the document at `at`. A supply line is not put
/// on a sheet: it is added to the switching device under `at` (`Panel::add_line`). Returns the
/// designation of the new device, or the reason it is refused.
pub fn drop_palette(
    project: &mut Project,
    elements: &[ElementDef],
    entry: &PaletteEntry,
    document: &Document,
    index: usize,
    at: (f32, f32),
) -> Result<String, String> {
    if entry.kind == DeviceKind::Line {
        let on = document
            .sheets
            .get(index)
            .and_then(|sheet| symbol_at(sheet, at))
            .and_then(|item| item.device())
            .map(|d| split_part(d).0.to_owned());
        return match on {
            Some(on) => project.panel.add_line(&on),
            None => Err("Линию питания бросают на аппарат на листе".to_owned()),
        };
    }
    let (sheet, number, at) = drop_target(document, index, at);
    Ok(drop_new(project, elements, entry, sheet, number, at))
}

/// Why a device (or a part of one, `K1/coil`) dragged from the tree cannot be put on a sheet: the
/// generator already draws its coil there (the device is bound to an output of the board), unless
/// the coil was put on a sheet by hand and is drawn as a symbol of its own. `None`: it can.
pub fn drop_refusal(sheets: &[Sheet], coil_at: &Xrefs, key: &str) -> Option<&'static str> {
    let (owner, part) = split_part(key);
    let hand_coil = crab_core::part_key(owner, crab_core::COIL);
    let coil_by_hand = sheets.iter().any(|s| {
        s.items
            .iter()
            .any(|i| i.device() == Some(hand_coil.as_str()))
    });
    // A coil (or any other part) can always be put by hand: what is put by hand wins over the
    // generator, which then leaves it out. Only the whole device the generator draws is refused.
    if part.is_some() || !coil_at.contains_key(owner) || coil_by_hand {
        return None;
    }
    Some("Это устройство уже нарисовано на листе управления")
}

/// Which way a layout key can be moved by hand: `(sideways, up and down)`. The supply line
/// (`bus:`), its rows (`rows:`) and its turn (`turn:`) move up and down only; the riser (`run:`)
/// sideways only.
pub fn move_axes(key: &str) -> (bool, bool) {
    let sideways =
        !(key.starts_with("bus:") || key.starts_with("rows:") || key.starts_with("turn:"));
    let up_down = !key.starts_with("run:");
    (sideways, up_down)
}

/// The offset of the symbol `key` after it is moved by `(dx, dy)`, along the axes it can move.
pub fn moved_shift(layout: &PanelLayout, key: &str, dx: f32, dy: f32) -> (f32, f32) {
    let (x, y) = layout.shift(key);
    let (sideways, up_down) = move_axes(key);
    (
        x + if sideways { dx } else { 0.0 },
        y + if up_down { dy } else { 0.0 },
    )
}

/// Puts back the automatic place of the symbol or the text `key`, and the wire `key` without its
/// bend points.
pub fn reset_layout(layout: &mut PanelLayout, key: &str) {
    layout.clear_symbol(key);
    while !layout.wire_points(key).is_empty() {
        layout.remove_wire_point(key, 0);
    }
}

/// Deletes a wire of the panel: a wire drawn by hand is removed, an automatic one is cut (the nets
/// leave it out).
pub fn delete_wire(panel: &mut Panel, key: &str) {
    if panel.links.iter().any(|l| l.key() == key) {
        panel.links.retain(|l| l.key() != key);
    } else if !panel.cut.iter().any(|c| c == key) {
        panel.cut.push(key.to_owned());
    }
}

/// Current origins `(device, (x, y))` of all device symbols on `sheet`.
pub fn symbol_origins(sheet: &Sheet) -> Vec<(String, (f32, f32))> {
    sheet
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Symbol {
                view,
                device,
                origin,
                ..
            } if *view != "board" && !device.contains('/') => Some((device.clone(), *origin)),
            _ => None,
        })
        .collect()
}

/// Keeps every device in `before` at its previous `(x, y)` on `sheet_id` after a manual power
/// connection (`feed_from`), by computing each symbol's offset relative to its new automatic
/// power-sheet slot in a single document pass.
pub fn keep_sheet_places(
    project: &mut Project,
    lib: &Library,
    sheet_id: Option<SheetId>,
    before: &[(String, (f32, f32))],
) {
    for (device, _) in before {
        project
            .panel_layout
            .clear_symbol(&symbol_key("power", device));
    }
    let Some(sheet_id) = sheet_id else {
        return;
    };
    let format = Format::from_code(&project.panel_layout.format).unwrap_or_default();
    let Ok((doc, _)) = crate::build_document_unchecked_in(project, lib, Lang::Ru, format) else {
        return;
    };
    let Some(sheet) = doc.sheets.iter().find(|s| s.id == Some(sheet_id)) else {
        return;
    };
    for (device, old_origin) in before {
        let auto = sheet.items.iter().find_map(|item| match &item.kind {
            ItemKind::Symbol {
                view: "power",
                device: d,
                origin,
                ..
            } if d == device => Some(*origin),
            _ => None,
        });
        if let Some((ax, ay)) = auto {
            let dx = old_origin.0 - ax;
            let dy = old_origin.1 - ay;
            if dx != 0.0 || dy != 0.0 {
                project
                    .panel_layout
                    .set_shift(&symbol_key("power", device), dx, dy);
            }
        }
    }
}

/// When a one- or two-pole device on a 400 V supply is wired by hand to a specific phase bus
/// (`L1`, `L2`, `L3`), records that phase on the device so it drops from the chosen bus instead
/// of defaulting to `L1`.
pub fn set_bus_phase(panel: &mut Panel, device: &str, bus_line: usize) {
    if panel.supply != crab_core::Supply::Ac400 {
        return;
    }
    let Some(&line) = crate::nets::mains(panel.supply).get(bus_line) else {
        return;
    };
    if !matches!(line, "L1" | "L2" | "L3") {
        return;
    }
    let Some(d) = panel.devices.iter_mut().find(|d| d.id == device) else {
        return;
    };
    match d.poles {
        Some(1) => d.conductors = vec![line.to_owned()],
        Some(2) => d.conductors = vec![line.to_owned(), "N".to_owned()],
        _ => {}
    }
}
