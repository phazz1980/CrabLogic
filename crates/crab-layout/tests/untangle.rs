//! «Разложить без наложений» (specs/canvas-rules, task 8).

use std::path::PathBuf;

use crab_core::{project, Library, Project};
use crab_layout::{
    route, untangle, untangle_sheet, violations, world, BoxItem, Rect, ViolationKind, World,
};

fn boxed(id: &str, x: i32, y: i32) -> BoxItem {
    BoxItem {
        id: id.into(),
        sheet: 1,
        rect: Rect { x, y, w: 60, h: 60 },
        ports: Vec::new(),
    }
}

/// No pair of blocks swapped places along x or along y.
fn order_kept(before: &World, after: &World) {
    for a in &before.blocks {
        for b in &before.blocks {
            let (a2, b2) = (after.block(&a.id).unwrap(), after.block(&b.id).unwrap());
            if a.rect.x < b.rect.x {
                assert!(
                    a2.rect.x <= b2.rect.x,
                    "{} and {} swapped along x",
                    a.id,
                    b.id
                );
            }
            if a.rect.y < b.rect.y {
                assert!(
                    a2.rect.y <= b2.rect.y,
                    "{} and {} swapped along y",
                    a.id,
                    b.id
                );
            }
        }
    }
}

#[test]
fn a_clear_sheet_stays_as_it_is() {
    let w = World {
        blocks: vec![boxed("a", 0, 0), boxed("b", 200, 0)],
        nets: Vec::new(),
    };
    assert!(untangle(&w).is_empty());
}

#[test]
fn overlapping_blocks_move_apart_a_little() {
    let w = World {
        blocks: vec![boxed("a", 0, 0), boxed("b", 30, 0)],
        nets: Vec::new(),
    };
    assert_eq!(untangle(&w), [("b".to_string(), (80, 0))]);
}

#[test]
fn every_example_untangles_without_clashes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, _) = Library::load(root.join("library")).unwrap();
    let mut broken = 0;
    for dir in std::fs::read_dir(root.join("examples")).unwrap() {
        let dir = dir.unwrap().path();
        if !project::is_project(&dir) {
            continue;
        }
        let mut p = Project::load(&dir).unwrap();
        let before = world(&p, &lib);
        let sheets: std::collections::BTreeSet<u32> =
            before.blocks.iter().map(|b| b.sheet).collect();
        for s in sheets {
            untangle_sheet(&mut p, &lib, s);
        }
        let after = world(&p, &lib);
        order_kept(&before, &after);
        let r = route(&after);
        for v in violations(&after, &r) {
            if v.kind == ViolationKind::Broken {
                broken += 1;
            } else {
                panic!("{}: {v:?}", dir.display());
            }
        }
    }
    eprintln!("unrouted inputs over all examples: {broken}");
}
