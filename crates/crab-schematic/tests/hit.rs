//! Hit-testing and the palette of the panel on the example `examples/pump` (read only).

use std::path::PathBuf;

use crab_core::{DeviceKind, Library, Project, SheetId};
use crab_schematic::edit::{drop_new, palette, PaletteEntry};
use crab_schematic::hit::{add_point_index, hit_at, item_bounds, Hit};
use crab_schematic::{build_document, Document, ItemKind, Lang, Op, PalettePart};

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

#[test]
fn shift_takes_a_designation_and_a_contact_table() {
    let (project, _, doc) = pump();
    let (mut labels, mut tables) = (0, 0);
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for item in &sheet.items {
            let Some(r) = item_bounds(sheet, item) else {
                continue;
            };
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let hit = hit_at(&doc, index, &project.panel, cx, cy, 1.0, true);
            match &item.kind {
                ItemKind::Label { key } if crab_core::text_of_key(key).is_none() => {
                    // The hit may be another text lying over this one, or the contact table the
                    // text is in (the table moves whole); never anything else.
                    let in_table = matches!(&hit, Some(Hit::Symbol { device, .. }) if device.ends_with("/table"));
                    assert!(
                        in_table || matches!(hit, Some(Hit::Label { .. } | Hit::Text { .. })),
                        "{key}: {hit:?}"
                    );
                    labels += 1;
                }
                ItemKind::Symbol { device, .. } if device.ends_with("/table") => {
                    if matches!(&hit, Some(Hit::Symbol { device: d, .. }) if d == device) {
                        tables += 1;
                    }
                }
                _ => {}
            }
        }
    }
    assert!(labels > 0, "no designation on the sheets of the pump");
    assert!(tables > 0, "no contact table taken with Shift");
}

#[test]
fn shift_on_a_text_of_a_contact_table_takes_the_whole_table() {
    let (project, _, doc) = pump();
    let mut checked = 0;
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for item in &sheet.items {
            let ItemKind::Label { key } = &item.kind else {
                continue;
            };
            // The texts of a table are keyed by it: `label:K1/table:…`.
            let Some(table) = key
                .strip_prefix("label:")
                .and_then(|k| k.split(':').next())
                .filter(|d| d.ends_with("/table"))
            else {
                continue;
            };
            let r = item_bounds(sheet, item).unwrap();
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let hit = hit_at(&doc, index, &project.panel, cx, cy, 1.0, true);
            assert!(
                matches!(&hit, Some(Hit::Symbol { device, .. }) if device == table),
                "{key}: {hit:?}"
            );
            checked += 1;
        }
    }
    assert!(
        checked > 0,
        "no text of a contact table on the sheets of the pump"
    );
}

/// The sheet (index) and the points of the route of the wire `key` in the document.
fn wire_on(doc: &Document, key: &str) -> (usize, Vec<(f32, f32)>) {
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for item in &sheet.items {
            if !matches!(&item.kind, ItemKind::Wire { key: k, .. } if k == key) {
                continue;
            }
            for &o in &item.ops {
                if let Op::Line { points, .. } = &sheet.ops[o] {
                    return (index, points.clone());
                }
            }
        }
    }
    panic!("no wire {key}");
}

/// The middle of the segment `a`-`b`.
fn middle(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// The document of the project with the bend points of the wire `key` set to `points`, in order.
fn bent(project: &mut Project, lib: &Library, key: &str, points: &[(f32, f32)]) -> Document {
    while !project.panel_layout.wire_points(key).is_empty() {
        project.panel_layout.remove_wire_point(key, 0);
    }
    for (index, &p) in points.iter().enumerate() {
        project.panel_layout.add_wire_point(key, index, p);
    }
    build_document(project, lib, Lang::Ru).unwrap().0
}

/// The pump, and the key of a wire of it.
fn long_wire() -> (Project, Library, String) {
    let (project, lib, doc) = pump();
    let keys: Vec<String> = doc
        .sheets
        .iter()
        .flat_map(|s| &s.items)
        .filter_map(|i| match &i.kind {
            ItemKind::Wire { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect();
    let key = keys
        .into_iter()
        .find(|key| wire_on(&doc, key).1.len() >= 2)
        .expect("a wire of the pump");
    (project, lib, key)
}

#[test]
fn a_click_on_a_bend_point_takes_the_point() {
    let (mut project, lib, key) = long_wire();
    let doc = bent(&mut project, &lib, &key, &[]);
    let (_, route) = wire_on(&doc, &key);
    let p = middle(route[0], route[1]);
    let doc = bent(&mut project, &lib, &key, &[p]);
    let (index, _) = wire_on(&doc, &key);
    let sheet = &doc.sheets[index];
    let marker = sheet
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Point { key: k, .. } if *k == key))
        .expect("a marker of the point");
    let r = item_bounds(sheet, marker).expect("the marker is drawn");
    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let hit = hit_at(&doc, index, &project.panel, x, y, 1.0, false);
    assert!(
        matches!(&hit, Some(Hit::Point { key: k, index: 0, .. }) if *k == key),
        "{hit:?}"
    );
}

#[test]
fn add_point_index_counts_the_points_before_the_place() {
    let (mut project, lib, key) = long_wire();
    let doc = bent(&mut project, &lib, &key, &[]);
    let (index, route) = wire_on(&doc, &key);
    let (a, b) = (route[0], route[route.len() - 1]);
    let snap = |v: f32| (v / 5.0).round() * 5.0;
    let at = |doc: &Document, p: (f32, f32)| add_point_index(&doc.sheets[index], &key, p);

    // No points: the first place whatever the point.
    let p1 = (snap(a.0 + 20.0), snap((a.1 + b.1) / 2.0));
    assert_eq!(at(&doc, p1), 0);

    // One point, off the wire: a place on the first stub is before it, on the last stub after it.
    let doc = bent(&mut project, &lib, &key, &[p1]);
    let (_, one) = wire_on(&doc, &key);
    let last = one.len() - 2;
    assert_eq!(at(&doc, middle(one[0], one[1])), 0);
    assert_eq!(at(&doc, middle(one[last], one[last + 1])), 1);

    // Two points: the second on the last stub, after the first. Before both 0, between them 1,
    // after both 2.
    let p2 = middle(one[last], one[last + 1]);
    let p2 = (snap(p2.0), snap(p2.1));
    let doc = bent(&mut project, &lib, &key, &[p1, p2]);
    let (_, two) = wire_on(&doc, &key);
    let first = two.iter().position(|&q| q == p1).unwrap();
    let last = two.len() - 2;
    assert_eq!(at(&doc, middle(two[0], two[1])), 0);
    assert_eq!(at(&doc, middle(two[first], two[first + 1])), 1);
    assert_eq!(at(&doc, middle(two[last], two[last + 1])), 2);
}
