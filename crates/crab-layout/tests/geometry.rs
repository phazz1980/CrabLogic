//! Clearances in the project check (specs/canvas-rules, task 9).

use std::path::PathBuf;

use crab_core::{DiagKind, Library, Project, Severity};
use crab_layout::check_geometry;

fn load(path: &str) -> (Project, Library) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (lib, _) = Library::load(root.join("../../library")).unwrap();
    (Project::load(root.join(path)).unwrap(), lib)
}

#[test]
fn blocks_on_top_of_each_other_are_a_warning_on_the_block() {
    let (p, lib) = load("tests/data/crooked");
    let d = check_geometry(&p, &lib);
    assert!(!d.is_empty());
    assert!(d
        .iter()
        .all(|d| d.kind == DiagKind::Geometry && d.severity == Severity::Warning));
    assert!(d.iter().any(|d| d.block.as_deref() == Some("a")), "{d:?}");
}

#[test]
fn a_tidy_sheet_has_no_geometry_warnings() {
    let (p, lib) = load("../../examples/pump");
    assert!(check_geometry(&p, &lib).is_empty());
}
