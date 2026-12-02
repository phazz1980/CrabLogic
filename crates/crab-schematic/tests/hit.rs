//! Hit-testing and the palette of the panel on the example `examples/pump` (read only).

use std::path::PathBuf;

use crab_core::{DeviceKind, Library, Project, SheetId};
use crab_schematic::edit::{drop_new, palette, PaletteEntry};
use crab_schematic::hit::{hit_at, item_bounds, Hit};
use crab_schematic::{build_document, Document, ItemKind, Lang, PalettePart};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn pump() -> (Project, Library, Document) {
    let (lib, errors) = Library::load(repo_path("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let project = Project::load(repo_path("examples/pump")).unwrap();
    let (doc, _) = build_document(&project, &lib, Lang::Ru).unwrap();
    (project, lib, doc)
}

#[test]
fn a_symbol_centre_gives_that_symbol() {
    let (project, _, doc) = pump();
    let mut found = 0;
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for item in &sheet.items {
            let ItemKind::Symbol { view, device, .. } = &item.kind else {
                continue;
            };
            if *view == "board" || device.contains('/') {
                continue;
            }
            let Some(r) = item_bounds(sheet, item) else {
                continue;
            };
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            match hit_at(&doc, index, &project.panel, cx, cy, 1.0, false) {
                Some(Hit::Symbol {
                    device: hit_device, ..
                }) if hit_device == *device => found += 1,
                // A reference or a terminal written on the symbol may take the press.
                Some(Hit::Ref { .. } | Hit::Port { .. } | Hit::Label { .. } | Hit::Text { .. }) => {
                }
                other => panic!("центр {device} на листе {index}: {other:?}"),
            }
        }
    }
    assert!(found > 0, "no symbol centre was hit");
}

#[test]
fn a_terminal_gives_the_port() {
    let (project, _, doc) = pump();
    let mut found = 0;
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for item in &sheet.items {
            let ItemKind::Symbol { view, ports, .. } = &item.kind else {
                continue;
            };
            if *view != "control" {
                continue;
            }
            for port in ports {
                if let Some(Hit::Port { .. }) =
                    hit_at(&doc, index, &project.panel, port.x, port.y, 1.0, false)
                {
                    found += 1;
                }
            }
        }
    }
    assert!(found > 0, "no terminal of a control symbol was hit");
}

#[test]
fn empty_paper_gives_nothing() {
    let (project, _, doc) = pump();
    for index in 0..doc.sheets.len() {
        assert_eq!(
            hit_at(&doc, index, &project.panel, 0.5, 0.5, 1.0, false),
            None,
            "sheet {index}"
        );
    }
}

#[test]
fn the_palette_has_groups_with_entries() {
    let groups = palette(&[]);
    assert_eq!(groups.len(), 7);
    let devices: usize = groups.iter().map(|(_, entries)| entries.len()).sum();
    assert!(devices > 0);
    let relay = groups
        .iter()
        .flat_map(|(_, entries)| entries)
        .filter(|e| e.kind == DeviceKind::Relay)
        .map(|e| e.id.as_str())
        .collect::<Vec<_>>();
    // The coil comes first, then the contact of a relay.
    assert_eq!(relay, ["relay/coil", "relay/contact"]);
    // The modules are empty without elements.
    let modules = groups.last().unwrap();
    assert!(modules.1.is_empty());
}

#[test]
fn a_dropped_entry_is_put_on_its_sheet() {
    let (mut project, _, _) = pump();
    let entry = palette(&[])
        .into_iter()
        .flat_map(|(_, entries)| entries)
        .find(|e| e.id == "breaker/whole")
        .expect("автомат в палитре");
    let id = drop_new(
        &mut project,
        &[],
        &entry,
        SheetId::Power(0),
        Some(2),
        (120.0, 340.0),
    );
    assert!(!id.is_empty());
    assert!(project.panel.device(&id).is_some(), "{id}");
    let placed = project.panel_layout.placed.get(&id).expect("placed");
    assert_eq!(
        (placed.sheet, placed.x, placed.y),
        (SheetId::Power(0), 120.0, 340.0)
    );
}

#[test]
fn a_relay_coil_entry_is_named_by_its_sheet() {
    let (mut project, _, _) = pump();
    let coil = PaletteEntry {
        id: "relay/coil".to_owned(),
        name: "Катушка".to_owned(),
        group: "Реле",
        kind: DeviceKind::Relay,
        part: PalettePart::Coil,
        element: None,
    };
    let id = drop_new(
        &mut project,
        &[],
        &coil,
        SheetId::Control(0),
        Some(4),
        (50.0, 50.0),
    );
    assert_eq!(id, "K4.1");
}

#[test]
fn shift_takes_a_free_text_even_over_a_symbol() {
    let (mut project, lib, _) = pump();
    let sheet = SheetId::Power(0);
    let id = project
        .panel_layout
        .add_text(sheet, 100.0, 100.0, "Надпись")
        .unwrap();
    let (doc, _) = build_document(&project, &lib, Lang::Ru).unwrap();
    let (index, s) = doc
        .sheets
        .iter()
        .enumerate()
        .find(|(_, s)| {
            s.items.iter().any(
                |i| matches!(&i.kind, ItemKind::Label { key } if *key == crab_core::text_key(id)),
            )
        })
        .expect("the text is an item of its sheet");
    let item = s
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Label { key } if *key == crab_core::text_key(id)))
        .unwrap();
    let r = item_bounds(s, item).unwrap();
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let hit = hit_at(&doc, index, &project.panel, cx, cy, 1.0, true);
    assert!(
        matches!(hit, Some(Hit::Text { id: got }) if got == id),
        "{hit:?}"
    );
}
