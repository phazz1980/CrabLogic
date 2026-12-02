//! The pump sheet as the browser canvas gets it, and the wires Rust lays for it
//! (specs/canvas-rules, task 13): the WASM build must give the same wires in `vitest`.

use std::path::PathBuf;

use crab_core::{Library, Project};
use crab_layout::{route, world};

#[test]
fn pump_snapshot_for_the_browser() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, _) = Library::load(root.join("library")).unwrap();
    let w = world(&Project::load(root.join("examples/pump")).unwrap(), &lib);
    let r = route(&w);
    let dir = root.join("ui-shared/src/layout");
    let write = |name: &str, text: String| {
        let path = dir.join(name);
        // Written only when changed, so a clean tree stays clean.
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&path, text).unwrap();
        }
    };
    write(
        "pump.world.json",
        serde_json::to_string_pretty(&w).unwrap() + "\n",
    );
    write(
        "pump.routes.json",
        serde_json::to_string_pretty(&r).unwrap() + "\n",
    );
    assert!(!r.nets.is_empty());
}

/// Saving and opening a project does not move a single wire point (specs/canvas-rules).
#[test]
fn wires_survive_save_and_open() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, _) = Library::load(root.join("library")).unwrap();
    for dir in std::fs::read_dir(root.join("examples")).unwrap() {
        let dir = dir.unwrap().path();
        if !crab_core::project::is_project(&dir) {
            continue;
        }
        let p = Project::load(&dir).unwrap();
        let bytes = p.archive_bytes(&[]).unwrap();
        let opened = Project::from_archive_bytes(&bytes, dir.join("p.crab")).unwrap();
        assert_eq!(
            route(&world(&p, &lib)),
            route(&world(&opened, &lib)),
            "{}",
            dir.display()
        );
    }
}
