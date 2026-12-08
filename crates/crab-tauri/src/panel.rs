//! Sheets of the electrical panel for the front end (`specs/tauri-ui/panel-api.md`).
//!
//! The drawing is made by `crab-schematic` with the format and the language the editor uses: the
//! format is stored in the project (`panel_layout.format`), the language is Russian as in the
//! interface. The types here are serde mirrors of the JSON contract, so the JSON does not depend on
//! the Rust types of the schematic crate.

use std::panic::{catch_unwind, AssertUnwindSafe};

use crab_core::panel_element::ElementDef;
use crab_core::{check_panel, DeviceKind, Library, Project, SheetId};
use crab_schematic::edit;
use crab_schematic::hit::{self, Bounds, Hit};
use crab_schematic::{
    build_document_unchecked_in, element_preview, Align, Document, Format, Item, ItemKind, Lang,
    Op, Sheet,
};
use serde::Serialize;

/// Width of a character of the text, as a part of its size (the bounding box is approximate).
const CHAR_RATIO: f32 = 0.5;

/// The sheets of the document: the page, the list and the number of errors of the panel.
#[derive(Debug, Serialize)]
pub struct PanelSheets {
    pub format: &'static str,
    pub lang: &'static str,
    pub page: Size,
    pub sheets: Vec<SheetInfo>,
    pub errors: usize,
}

/// One sheet of the list. `id` is the short designation of a drawing sheet (`P1`, `C1`, `F1`);
/// the title sheet and the tables have none.
#[derive(Debug, Serialize)]
pub struct SheetInfo {
    pub index: usize,
    pub title: String,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The sheet as the commands name it (`power:0`, `control:1`, `free:2`); none for the title
    /// and the tables.
    pub sheet_id: Option<String>,
}

/// One sheet with its drawing: the frame and the body as operations, and the items of the body.
#[derive(Debug, Serialize)]
pub struct PanelSheet {
    pub index: usize,
    pub title: String,
    pub page: Size,
    pub frame: Vec<OpJson>,
    pub ops: Vec<OpJson>,
    pub items: Vec<ItemJson>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

/// One drawing operation; the tag `op` names its kind.
#[derive(Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OpJson {
    Line {
        points: Vec<[f32; 2]>,
        width: f32,
        dashed: bool,
        rgb: String,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        width: f32,
        rgb: String,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
        width: f32,
        rgb: String,
    },
    Dot {
        x: f32,
        y: f32,
        r: f32,
        rgb: String,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        size: f32,
        align: &'static str,
        bold: bool,
        turn: u8,
        rgb: String,
    },
}

/// A symbol, a wire, a label, a supply line or a line row of a sheet, with the indices of its
/// operations and the box `[x, y, w, h]` they cover.
#[derive(Debug, Serialize)]
pub struct ItemJson {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The position of a wire point among the points of its wire (`kind: "point"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// Turn and font size set by hand on a label (`size` 0 as drawn), and the size it is drawn at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn_size: Option<f32>,
    pub ops: Vec<usize>,
    pub bbox: [f32; 4],
}

/// The sheets of the open project, the page of the drawing and the number of errors of the panel.
pub fn sheets(p: &Project, lib: &Library) -> Result<PanelSheets, String> {
    let doc = build(p, lib)?;
    Ok(PanelSheets {
        format: doc.page.format.name(),
        lang: Lang::Ru.code(),
        page: page_size(&doc),
        sheets: doc
            .sheets
            .iter()
            .enumerate()
            .map(|(index, sheet)| SheetInfo {
                index,
                title: sheet.title.clone(),
                kind: kind_of(sheet, index),
                id: designation(sheet.id),
                sheet_id: sheet.id.map(|id| id.to_string()),
            })
            .collect(),
        errors: check_panel(p, lib).errors().count(),
    })
}

/// One sheet (from 0) of the open project. An index past the last sheet is an error.
pub fn sheet(p: &Project, lib: &Library, index: usize) -> Result<PanelSheet, String> {
    let doc = build(p, lib)?;
    let sheet = doc
        .sheets
        .get(index)
        .ok_or_else(|| format!("Нет листа {index}"))?;
    Ok(PanelSheet {
        index,
        title: sheet.title.clone(),
        page: page_size(&doc),
        frame: doc.frame_ops(index, Lang::Ru).iter().map(op_json).collect(),
        ops: sheet.ops.iter().map(op_json).collect(),
        items: sheet
            .items
            .iter()
            .map(|item| item_json(item, &sheet.ops, &p.panel_layout))
            .collect(),
    })
}

/// The document of the project in the format stored in the project and in Russian. A drawing
/// that fails must not take the program with it, so a panic is an error too (as in the editor).
/// Unchecked: the view must show a panel that is still being drawn (PDF export checks).
pub(crate) fn build(p: &Project, lib: &Library) -> Result<Document, String> {
    let format = Format::from_code(&p.panel_layout.format).unwrap_or_default();
    let built = catch_unwind(AssertUnwindSafe(|| {
        build_document_unchecked_in(p, lib, Lang::Ru, format)
    }));
    match built {
        Ok(Ok((doc, _))) => Ok(doc),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("Не удалось построить листы".to_owned()),
    }
}

fn page_size(doc: &Document) -> Size {
    let (w, h) = doc.page_size();
    Size { w, h }
}

/// `title` for the first sheet without a drawing id, `table` for the other ones.
fn kind_of(sheet: &Sheet, index: usize) -> &'static str {
    match sheet.id {
        Some(SheetId::Power(_)) => "power",
        Some(SheetId::Control(_)) => "control",
        Some(SheetId::Free(_)) => "free",
        None if index == 0 => "title",
        None => "table",
    }
}

/// `P1`, `C1` or `F1`: the letter of the kind and the number of the sheet from 1.
fn designation(id: Option<SheetId>) -> Option<String> {
    let (letter, number) = match id? {
        SheetId::Power(n) => ('P', n),
        SheetId::Control(n) => ('C', n),
        SheetId::Free(n) => ('F', n),
    };
    Some(format!("{letter}{}", number + 1))
}

fn rgb_text((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn align_text(align: Align) -> &'static str {
    match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}

pub(crate) fn op_json(op: &Op) -> OpJson {
    match op {
        Op::Line {
            points,
            width,
            dashed,
            rgb,
        } => OpJson::Line {
            points: points.iter().map(|&(x, y)| [x, y]).collect(),
            width: *width,
            dashed: *dashed,
            rgb: rgb_text(*rgb),
        },
        Op::Rect {
            x,
            y,
            w,
            h,
            width,
            rgb,
        } => OpJson::Rect {
            x: *x,
            y: *y,
            w: *w,
            h: *h,
            width: *width,
            rgb: rgb_text(*rgb),
        },
        Op::Circle {
            x,
            y,
            r,
            width,
            rgb,
        } => OpJson::Circle {
            x: *x,
            y: *y,
            r: *r,
            width: *width,
            rgb: rgb_text(*rgb),
        },
        Op::Dot { x, y, r, rgb } => OpJson::Dot {
            x: *x,
            y: *y,
            r: *r,
            rgb: rgb_text(*rgb),
        },
        Op::Text {
            x,
            y,
            text,
            size,
            align,
            bold,
            turn,
            rgb,
        } => OpJson::Text {
            x: *x,
            y: *y,
            text: text.clone(),
            size: *size,
            align: align_text(*align),
            bold: *bold,
            turn: *turn,
            rgb: rgb_text(*rgb),
        },
    }
}

fn item_json(item: &Item, ops: &[Op], layout: &crab_core::PanelLayout) -> ItemJson {
    let mut json = ItemJson {
        kind: "",
        device: None,
        view: None,
        key: None,
        index: None,
        turn: None,
        size: None,
        drawn_size: None,
        ops: item.ops.clone(),
        bbox: [0.0; 4],
    };
    match &item.kind {
        ItemKind::Symbol { view, device, .. } => {
            json.kind = "symbol";
            json.device = Some(device.clone());
            json.view = Some(view);
            // The layout key a drag of the symbol moves (`power:K1`); the board has none.
            json.key = crab_schematic::hit::movable(item).map(|(_, key)| key);
        }
        ItemKind::Wire { key, .. } => {
            json.kind = "wire";
            json.key = Some(key.clone());
        }
        ItemKind::Point { key, index } => {
            json.kind = "point";
            json.key = Some(key.clone());
            json.index = Some(*index);
        }
        ItemKind::Label { key } => {
            json.kind = "label";
            json.key = Some(key.clone());
            let (turn, size) = layout.label_style(key);
            json.turn = Some(turn);
            json.size = Some(size);
            // The first text of the label shows the size it is drawn at now.
            json.drawn_size = Some(
                item.ops
                    .iter()
                    .find_map(|&i| match ops.get(i) {
                        Some(Op::Text { size, .. }) => Some(*size),
                        _ => None,
                    })
                    .unwrap_or(12.0),
            );
        }
        ItemKind::Bus { index, k } => {
            json.kind = "bus";
            // The layout key the line moves by, as the hit reports it (`bus:<sheet>:<line>`).
            json.key = Some(crab_core::panel_layout::bus_key(*index, *k));
        }
        ItemKind::LineRow { device } => {
            json.kind = "line_row";
            json.device = Some(device.clone());
        }
    }
    json.bbox = bbox_of(item.ops.iter().filter_map(|&i| ops.get(i)));
    json
}

/// The box `[x, y, w, h]` covering the operations; all zero when there are none.
fn bbox_of<'a>(ops: impl Iterator<Item = &'a Op>) -> [f32; 4] {
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for op in ops {
        for (x0, y0, x1, y1) in extent(op) {
            bounds = Some(match bounds {
                None => (x0, y0, x1, y1),
                Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            });
        }
    }
    match bounds {
        Some((x0, y0, x1, y1)) => [x0, y0, x1 - x0, y1 - y0],
        None => [0.0; 4],
    }
}

/// The box of one operation as `(x0, y0, x1, y1)`; a line gives one box per point.
fn extent(op: &Op) -> Vec<(f32, f32, f32, f32)> {
    match op {
        Op::Line { points, .. } => points.iter().map(|&(x, y)| (x, y, x, y)).collect(),
        Op::Rect { x, y, w, h, .. } => vec![(*x, *y, x + w, y + h)],
        Op::Circle { x, y, r, .. } | Op::Dot { x, y, r, .. } => {
            vec![(x - r, y - r, x + r, y + r)]
        }
        Op::Text {
            x,
            y,
            text,
            size,
            align,
            turn,
            ..
        } => {
            let len = text.chars().count() as f32 * CHAR_RATIO * size;
            // Along the run of the text from its start: `a` to `b` (as `hit::op_bounds`).
            let (a, b) = match align {
                Align::Left => (0.0, len),
                Align::Center => (-len / 2.0, len / 2.0),
                Align::Right => (-len, 0.0),
            };
            // Turned text: 1 runs up from `y`, 2 runs left from `x`, 3 runs down from `y`.
            let (x0, y0, x1, y1) = match turn % 4 {
                1 => (x - size / 2.0, y - b, x + size / 2.0, y - a),
                2 => (x - b, y - size / 2.0, x - a, y + size / 2.0),
                3 => (x - size / 2.0, y + a, x + size / 2.0, y + b),
                _ => (x + a, y - size / 2.0, x + b, y + size / 2.0),
            };
            vec![(x0, y0, x1, y1)]
        }
    }
}

/// What a mouse press on a sheet grabs, as the front end gets it: the variant in `what`
/// (`crab_schematic::hit::Hit`, see `specs/tauri-ui/panel-api.md`).
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum HitJson {
    Port {
        device: String,
        port: String,
        x: f32,
        y: f32,
    },
    Point {
        key: String,
        index: usize,
        x: f32,
        y: f32,
    },
    Label {
        key: String,
    },
    Text {
        id: u32,
    },
    Symbol {
        device: String,
        view: &'static str,
        key: String,
    },
    Wire {
        key: String,
    },
    Bus {
        index: usize,
        k: usize,
        key: String,
    },
    BusEnd {
        index: usize,
        k: usize,
        to: usize,
    },
    LineRow {
        device: String,
        key: String,
    },
    Ref {
        sheet: usize,
        zone: String,
    },
}

/// The front end's view of a [`Hit`]. A wire end is only grabbed with Ctrl, which the front end
/// does not send, so it reads as the wire. The old bend and jog handles are no longer made: `None`.
pub fn hit_json(hit: Hit) -> Option<HitJson> {
    Some(match hit {
        Hit::Port { device, port, x, y } => HitJson::Port { device, port, x, y },
        Hit::Point { key, index, x, y } => HitJson::Point { key, index, x, y },
        Hit::Label { key } => HitJson::Label { key },
        Hit::Text { id } => HitJson::Text { id },
        Hit::Symbol { device, view, key } => HitJson::Symbol { device, view, key },
        Hit::Wire { key } | Hit::WireEnd { key, .. } => HitJson::Wire { key },
        Hit::Bus { index, k, key } => HitJson::Bus { index, k, key },
        Hit::BusEnd { index, k, to } => HitJson::BusEnd { index, k, to },
        Hit::LineRow { device, key } => HitJson::LineRow { device, key },
        Hit::Ref { sheet, zone } => HitJson::Ref { sheet, zone },
        Hit::Bend { .. } | Hit::Jog { .. } | Hit::JogLevel { .. } => return None,
    })
}

/// What a rubber-band frame on a sheet takes: the devices whose symbols touch it and the wire keys
/// with a point in it.
#[derive(Debug, PartialEq, Serialize)]
pub struct PanelGroup {
    pub devices: Vec<String>,
    pub wires: Vec<String>,
}

/// The group picked by the frame from the corner `(x0, y0)` to `(x1, y1)` (any order) on `sheet`.
pub fn group(sheet: &Sheet, x0: f32, y0: f32, x1: f32, y1: f32) -> PanelGroup {
    let frame = Bounds::from_min_max(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
    let (devices, wires) = hit::group_in(sheet, frame);
    PanelGroup { devices, wires }
}

/// A group of the palette and its entries.
#[derive(Debug, Serialize)]
pub struct PaletteGroupJson {
    pub group: &'static str,
    pub items: Vec<PaletteItemJson>,
}

/// One entry of the palette: the `id` to drop it by (`panel_drop`), its name and its picture.
#[derive(Debug, Serialize)]
pub struct PaletteItemJson {
    pub id: String,
    pub name: String,
    pub preview: PreviewJson,
}

/// The picture of an entry: its box on the page of the picture (`x`, `y` the corner, `w`, `h` the
/// size) and its operations, drawn around the origin of the picture.
#[derive(Debug, Serialize)]
pub struct PreviewJson {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub ops: Vec<OpJson>,
}

/// The palette of the panel: the groups in their order (`crab_schematic::edit::palette`). The
/// modules are the `elements` (see `AppState::panel_elements`).
pub fn palette(p: &Project, elements: &[ElementDef]) -> Vec<PaletteGroupJson> {
    edit::palette(elements)
        .into_iter()
        .map(|(group, entries)| PaletteGroupJson {
            group,
            items: entries
                .into_iter()
                .map(|entry| {
                    let picture = match entry.element.and_then(|i| elements.get(i)) {
                        Some(element) if entry.kind == DeviceKind::Module => {
                            element_preview(element)
                        }
                        _ => crab_schematic::preview(entry.kind, entry.part, p.panel.supply),
                    };
                    PaletteItemJson {
                        id: entry.id,
                        name: entry.name,
                        preview: PreviewJson {
                            x: picture.min.0,
                            y: picture.min.1,
                            w: picture.max.0 - picture.min.0,
                            h: picture.max.1 - picture.min.1,
                            ops: picture.ops.iter().map(op_json).collect(),
                        },
                    }
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::state::{AppState, PanelEdit};

    fn pump_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump")
    }

    fn open_pump() -> AppState {
        let mut state = AppState::new();
        state.open(&pump_path()).expect("examples/pump opens");
        state
    }

    fn inside(bbox: [f32; 4], page: Size) -> bool {
        let [x, y, w, h] = bbox;
        x >= 0.0 && y >= 0.0 && x + w <= page.w && y + h <= page.h
    }

    #[test]
    fn sheets_start_with_title_sheet() {
        let state = open_pump();
        let list = state.panel_sheets().expect("sheets of pump");
        assert!(!list.sheets.is_empty());
        assert_eq!(list.sheets[0].kind, "title");
        assert_eq!(list.sheets[0].index, 0);
        assert!(list.sheets[0].id.is_none());
        assert_eq!(list.format, "A3");
        assert_eq!(list.lang, "ru");
    }

    #[test]
    fn drawing_sheet_has_ops_and_symbol_inside_page() {
        let state = open_pump();
        let list = state.panel_sheets().expect("sheets of pump");
        let drawing = list
            .sheets
            .iter()
            .find(|s| matches!(s.kind, "power" | "control"))
            .expect("pump has a drawing sheet");
        assert!(drawing.id.is_some());
        let sheet = state.panel_sheet(drawing.index).expect("drawing sheet");
        assert!(!sheet.ops.is_empty());
        assert!(!sheet.frame.is_empty());
        let symbol = sheet
            .items
            .iter()
            .find(|i| i.kind == "symbol")
            .expect("a symbol on the drawing sheet");
        assert!(symbol.device.is_some());
        assert!(inside(symbol.bbox, sheet.page), "bbox {:?}", symbol.bbox);
    }

    #[test]
    fn op_json_has_tag_and_color() {
        let state = open_pump();
        let list = state.panel_sheets().expect("sheets of pump");
        let drawing = list
            .sheets
            .iter()
            .find(|s| matches!(s.kind, "power" | "control"))
            .expect("drawing sheet");
        let sheet = state.panel_sheet(drawing.index).expect("drawing sheet");
        let json = serde_json::to_value(&sheet).expect("json");
        let ops = json["ops"].as_array().expect("ops array");
        for op in ops {
            let tag = op["op"].as_str().expect("op tag");
            assert!(matches!(tag, "line" | "rect" | "circle" | "dot" | "text"));
            let rgb = op["rgb"].as_str().expect("rgb string");
            assert_eq!(rgb.len(), 7);
            assert!(rgb.starts_with('#'));
        }
        let text = ops
            .iter()
            .find(|op| op["op"] == "text")
            .expect("a text op on the sheet");
        assert!(text["text"].is_string());
        assert!(matches!(
            text["align"].as_str(),
            Some("left" | "center" | "right")
        ));
    }

    #[test]
    fn index_out_of_range_is_russian_error() {
        let state = open_pump();
        let count = state.panel_sheets().expect("sheets").sheets.len();
        let err = state.panel_sheet(count + 5).expect_err("no such sheet");
        assert_eq!(err, format!("Нет листа {}", count + 5));
    }

    #[test]
    fn sheet_ids_name_the_drawing_sheets_as_the_commands_do() {
        let state = open_pump();
        for sheet in state.panel_sheets().expect("sheets").sheets {
            match sheet.kind {
                "power" | "control" | "free" => {
                    let id = sheet.sheet_id.expect("drawing sheet has an id");
                    assert!(id.starts_with(sheet.kind), "{id}");
                }
                _ => assert_eq!(sheet.sheet_id, None, "{}", sheet.title),
            }
        }
    }

    /// The first symbol of the sheet `index` that is drawn on a device (not a part, not the board),
    /// with its view and the centre of its box.
    fn symbol_centre(state: &AppState, index: usize) -> Option<(String, &'static str, f32, f32)> {
        let sheet = state.panel_sheet(index).ok()?;
        sheet.items.iter().find_map(|item| {
            let device = item.device.as_ref()?;
            let view = item.view?;
            if item.kind != "symbol" || device.contains('/') || view == "board" {
                return None;
            }
            let [x, y, w, h] = item.bbox;
            Some((device.clone(), view, x + w / 2.0, y + h / 2.0))
        })
    }

    /// The first wire of the sheet `index` with its key.
    fn wire_key(state: &AppState, index: usize) -> Option<String> {
        let sheet = state.panel_sheet(index).ok()?;
        sheet
            .items
            .iter()
            .find(|item| item.kind == "wire")
            .and_then(|item| item.key.clone())
    }

    #[test]
    fn a_press_on_a_symbol_grabs_it_and_empty_paper_grabs_nothing() {
        let state = open_pump();
        let count = state.panel_sheets().expect("sheets").sheets.len();
        let mut found = 0;
        for index in 1..count {
            let Some((device, _, x, y)) = symbol_centre(&state, index) else {
                continue;
            };
            found += 1;
            match state.panel_hit(index, x, y, 1.0, false).expect("hit") {
                Some(HitJson::Symbol { device: hit, .. }) => assert_eq!(hit, device),
                // A reference or a terminal written over the symbol may take the press.
                other => assert!(
                    matches!(
                        other,
                        Some(HitJson::Ref { .. } | HitJson::Port { .. } | HitJson::Label { .. })
                    ),
                    "{device}: {other:?}"
                ),
            }
        }
        assert!(found > 0, "no symbol on the sheets of the pump");
        assert_eq!(state.panel_hit(1, 0.5, 0.5, 1.0, false).expect("hit"), None);
    }

    #[test]
    fn the_palette_has_its_groups_and_pictures() {
        let state = open_pump();
        let groups = state.panel_palette().expect("palette");
        assert_eq!(groups.len(), 7);
        assert!(groups
            .iter()
            .all(|g| !g.items.is_empty() || g.group == "Модули"));
        let breaker = groups
            .iter()
            .flat_map(|g| &g.items)
            .find(|item| item.id == "breaker/whole")
            .expect("the breaker is in the palette");
        assert!(!breaker.preview.ops.is_empty());
        assert!(breaker.preview.w > 0.0 && breaker.preview.h > 0.0);
    }

    #[test]
    fn a_dropped_entry_is_a_device_on_its_sheet_and_one_undo_step() {
        let mut state = open_pump();
        let before = state.project_copy().expect("project").panel.devices.len();
        let id = state
            .panel_drop("breaker/whole", 1, 120.0, 340.0)
            .expect("drop");
        let project = state.project_copy().expect("project");
        assert!(project.panel.device(&id).is_some(), "{id}");
        let placed = project.panel_layout.placed.get(&id).expect("placed");
        assert_eq!((placed.x, placed.y), (120.0, 340.0));
        assert!(state.undo());
        assert_eq!(
            state.project_copy().expect("project").panel.devices.len(),
            before
        );
        assert!(state.panel_drop("нет такого", 1, 0.0, 0.0).is_err());
    }

    #[test]
    fn layout_moves_bends_and_resets_and_a_wire_can_be_deleted() {
        let mut state = open_pump();
        let count = state.panel_sheets().expect("sheets").sheets.len();
        let (device, view, _, _) = (1..count)
            .find_map(|index| symbol_centre(&state, index))
            .expect("a symbol");
        let key = crab_core::symbol_key(view, &device);
        state
            .panel_layout_edit(PanelEdit::Move {
                key: key.clone(),
                dx: 8.0,
                dy: 4.0,
            })
            .expect("move");
        assert_ne!(
            state
                .project_copy()
                .expect("project")
                .panel_layout
                .shift(&key),
            (0.0, 0.0)
        );
        state
            .panel_layout_edit(PanelEdit::Reset { key: key.clone() })
            .expect("reset");
        assert_eq!(
            state
                .project_copy()
                .expect("project")
                .panel_layout
                .shift(&key),
            (0.0, 0.0)
        );

        let wire = (1..count)
            .find_map(|index| wire_key(&state, index))
            .expect("a wire");
        state.panel_delete_wire(&wire).expect("delete");
        let panel = state.project_copy().expect("project").panel;
        assert!(
            panel.cut.contains(&wire) || !panel.links.iter().any(|l| l.key() == wire),
            "{wire}"
        );
    }

    #[test]
    fn a_frame_takes_the_devices_on_the_page_and_nothing_far_outside() {
        let state = open_pump();
        let drawing = state
            .panel_sheets()
            .expect("sheets")
            .sheets
            .iter()
            .find(|s| matches!(s.kind, "power" | "control"))
            .map(|s| s.index)
            .expect("drawing sheet");
        let page = state.panel_sheet(drawing).expect("sheet").page;
        // The corners in either order give the same frame.
        let whole = state
            .panel_group(drawing, page.w, page.h, 0.0, 0.0)
            .expect("group");
        assert!(!whole.devices.is_empty(), "no device on the page");
        let far = state
            .panel_group(drawing, -9000.0, -9000.0, -8000.0, -8000.0)
            .expect("group");
        assert!(far.devices.is_empty() && far.wires.is_empty());
    }

    #[test]
    fn moving_many_keys_is_one_undo_step() {
        let mut state = open_pump();
        let count = state.panel_sheets().expect("sheets").sheets.len();
        let keys: Vec<String> = (1..count)
            .filter_map(|index| state.panel_sheet(index).ok())
            .flat_map(|sheet| sheet.items)
            .filter(|item| item.kind == "symbol")
            .filter_map(|item| item.key)
            .take(2)
            .collect();
        assert_eq!(keys.len(), 2, "two movable symbols in pump");
        state
            .panel_layout_edit(PanelEdit::MoveMany {
                keys: keys.clone(),
                dx: 8.0,
                dy: 4.0,
            })
            .expect("move many");
        let layout = state.project_copy().expect("project").panel_layout;
        for key in &keys {
            assert_ne!(layout.shift(key), (0.0, 0.0), "{key}");
        }
        assert!(state.undo());
        let layout = state.project_copy().expect("project").panel_layout;
        for key in &keys {
            assert_eq!(layout.shift(key), (0.0, 0.0), "{key}");
        }
    }
}
