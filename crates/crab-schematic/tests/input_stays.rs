//! Scratch reproduction: the input breaker must stay across the entering lines when another
//! device is connected to it.

use std::path::PathBuf;

use crab_core::{Library, Project};
use crab_schematic::{build_document_unchecked, ItemKind, Lang};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn library() -> Library {
    Library::load(repo_path("library")).unwrap().0
}

fn project(panel: &str) -> Project {
    let mut p = Project::load(repo_path("examples/pump")).unwrap();
    p.panel = toml::from_str(panel).unwrap();
    p
}

fn origins(project: &Project) -> Vec<(String, (f32, f32))> {
    let (doc, _) = build_document_unchecked(project, &library(), Lang::Ru).unwrap();
    let mut out = Vec::new();
    for sheet in &doc.sheets {
        for i in &sheet.items {
            if let ItemKind::Symbol {
                view: "power",
                device,
                origin,
                ..
            } = &i.kind
            {
                out.push((device.clone(), *origin));
            }
        }
    }
    out
}

const PANEL: &str = r#"
supply = "ac400"
[[device]]
id = "X1"
kind = "feed"
[[device]]
id = "Q2.1"
kind = "breaker"
[[device]]
id = "Q2.2"
kind = "breaker"
from = "Q2.1"
[[device]]
id = "Q2.3"
kind = "switch"
free = true
"#;

#[test]
fn scratch_input_breaker_stays_when_a_device_is_connected_to_it() {
    let mut project = project(PANEL);
    let before = origins(&project);
    println!("before: {before:?}");
    project.panel.feed_from("Q2.3", Some("Q2.1")).unwrap();
    let after = origins(&project);
    println!("after: {after:?}");
    let q21 = |v: &[(String, (f32, f32))]| v.iter().find(|(d, _)| d == "Q2.1").unwrap().1;
    assert_eq!(q21(&before), q21(&after), "Q2.1 moved");
}
