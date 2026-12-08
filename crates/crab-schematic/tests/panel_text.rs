//! Free texts on the drawing sheets (`specs/panel-text`).

use std::path::PathBuf;

use crab_core::{Library, Project, SheetId};
use crab_schematic::{build_document_unchecked, ItemKind, Lang, Op};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

const PANEL: &str = r#"
supply = "ac230"

[[device]]
id = "X1"
kind = "feed"

[[device]]
id = "Q1"
kind = "breaker"
load = "M1"

[[device]]
id = "M1"
kind = "motor"
"#;

/// The lines of the free text `key` on the sheet with the id `id`: their texts and heights.
fn lines(project: &Project, id: SheetId, key: &str) -> Vec<(String, f32)> {
    let (lib, _) = Library::load(repo_path("library")).unwrap();
    let doc = build_document_unchecked(project, &lib, Lang::Ru).unwrap().0;
    let mut found = Vec::new();
    for sheet in &doc.sheets {
        for item in &sheet.items {
            if !matches!(&item.kind, ItemKind::Label { key: k } if k == key) {
                continue;
            }
            assert_eq!(sheet.id, Some(id), "the text stands on another sheet");
            for &o in &item.ops {
                if let Op::Text { text, y, .. } = &sheet.ops[o] {
                    found.push((text.clone(), *y));
                }
            }
        }
    }
    found
}

#[test]
fn a_free_text_is_drawn_on_its_sheet_line_under_line() {
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str(PANEL).unwrap();
    let layout = &mut project.panel_layout;
    let id = layout
        .add_text(SheetId::Power(0), 100.0, 200.0, "Шкаф 1\nВвод 230 В")
        .unwrap();
    let key = crab_core::text_key(id);
    let found = lines(&project, SheetId::Power(0), &key);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, "Шкаф 1");
    assert_eq!(found[1].0, "Ввод 230 В");
    assert!(found[1].1 > found[0].1, "the second line stands lower");

    // Moved by hand: the offset of its key moves every line.
    project.panel_layout.set_shift(&key, 50.0, 20.0);
    let moved = lines(&project, SheetId::Power(0), &key);
    assert!((moved[0].1 - found[0].1 - 20.0).abs() < 0.01);
}

#[test]
fn an_empty_free_text_still_shows_a_mark() {
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str(PANEL).unwrap();
    let id = project
        .panel_layout
        .add_text(SheetId::Power(0), 100.0, 200.0, "")
        .unwrap();
    let found = lines(&project, SheetId::Power(0), &crab_core::text_key(id));
    assert_eq!(found.len(), 1);
}
