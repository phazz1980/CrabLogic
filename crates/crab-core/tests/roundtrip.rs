//! A saved project opens byte for byte (specs/canvas-rules): saving what was opened gives the
//! same archive.

use std::path::PathBuf;

use crab_core::Project;

fn examples() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| crab_core::project::is_project(p))
        .collect();
    all.sort();
    all
}

#[test]
fn examples_save_identical() {
    let all = examples();
    assert!(all.len() > 10, "examples not found");
    for dir in all {
        let first = Project::load(&dir).unwrap().archive_bytes(&[]).unwrap();
        let opened = Project::from_archive_bytes(&first, dir.join("p.crab")).unwrap();
        let second = opened.archive_bytes(&[]).unwrap();
        assert!(
            first == second,
            "{} changes on open and save",
            dir.display()
        );
        let again = opened.archive_bytes(&[]).unwrap();
        assert!(second == again, "{} saves differently twice", dir.display());
    }
}
