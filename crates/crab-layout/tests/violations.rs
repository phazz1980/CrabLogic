//! Clearances on the canvas (specs/canvas-rules, task 5), on hand-made sheets.

use crab_core::PortRef;
use crab_layout::{
    violations, BoxItem, Net, NetPath, PortPin, Rect, Routes, Sink, ViolationKind, World,
};

fn boxed(id: &str, x: i32, y: i32, w: i32, h: i32) -> BoxItem {
    BoxItem {
        id: id.into(),
        sheet: 1,
        rect: Rect { x, y, w, h },
        ports: vec![
            PortPin {
                name: "in".into(),
                output: false,
                at: (x, y + 30),
            },
            PortPin {
                name: "out".into(),
                output: true,
                at: (x + w, y + 30),
            },
        ],
    }
}

fn world(blocks: Vec<BoxItem>) -> World {
    let mut blocks = blocks;
    blocks.sort_by(|a, b| a.id.cmp(&b.id));
    World {
        blocks,
        nets: Vec::new(),
    }
}

fn kinds(w: &World, r: &Routes) -> Vec<ViolationKind> {
    violations(w, r).into_iter().map(|v| v.kind).collect()
}

fn path(net: usize, segments: &[[(i32, i32); 2]]) -> NetPath {
    NetPath {
        net,
        segments: segments.to_vec(),
        junctions: Vec::new(),
        broken: Vec::new(),
        branches: Vec::new(),
    }
}

fn net(from: &str, to: &str) -> Net {
    Net {
        from: from.parse::<PortRef>().unwrap(),
        sinks: vec![Sink {
            port: to.parse().unwrap(),
            bend: None,
            broken: false,
        }],
    }
}

#[test]
fn empty_sheet_has_no_violations() {
    assert!(violations(&World::default(), &Routes::default()).is_empty());
}

#[test]
fn blocks_29_apart_break_the_rule_30_do_not() {
    let near = world(vec![boxed("a", 0, 0, 60, 60), boxed("b", 89, 0, 60, 60)]);
    assert_eq!(
        kinds(&near, &Routes::default()),
        [ViolationKind::BlockBlock]
    );
    let ok = world(vec![boxed("a", 0, 0, 60, 60), boxed("b", 90, 0, 60, 60)]);
    assert!(kinds(&ok, &Routes::default()).is_empty());
}

#[test]
fn blocks_on_different_sheets_never_clash() {
    let mut b = boxed("b", 0, 0, 60, 60);
    b.sheet = 2;
    let w = world(vec![boxed("a", 0, 0, 60, 60), b]);
    assert!(kinds(&w, &Routes::default()).is_empty());
}

#[test]
fn wire_9_from_a_foreign_block_breaks_the_rule_10_does_not() {
    let mut w = world(vec![boxed("a", 0, 0, 60, 60)]);
    w.nets = vec![net("x.out", "y.in")];
    let near = Routes {
        nets: vec![path(0, &[[(-100, 69), (200, 69)]])],
    };
    assert_eq!(kinds(&w, &near), [ViolationKind::WireBlock]);
    let ok = Routes {
        nets: vec![path(0, &[[(-100, 70), (200, 70)]])],
    };
    assert!(kinds(&w, &ok).is_empty());
}

#[test]
fn a_wire_enters_its_own_block_at_the_port_only() {
    let mut w = world(vec![boxed("a", 0, 0, 60, 60), boxed("b", 200, 0, 60, 60)]);
    w.nets = vec![net("a.out", "b.in")];
    let ok = Routes {
        nets: vec![path(0, &[[(60, 30), (200, 30)]])],
    };
    assert!(kinds(&w, &ok).is_empty());
    let through = Routes {
        nets: vec![path(0, &[[(30, 30), (230, 30)]])],
    };
    assert!(kinds(&w, &through).contains(&ViolationKind::WireBlock));
}

#[test]
fn parallel_wires_of_two_signals_9_apart_break_the_rule_10_do_not() {
    let w = World {
        nets: vec![net("x.out", "y.in"), net("z.out", "q.in")],
        ..World::default()
    };
    let near = Routes {
        nets: vec![
            path(0, &[[(0, 100), (300, 100)]]),
            path(1, &[[(50, 109), (250, 109)]]),
        ],
    };
    assert_eq!(kinds(&w, &near), [ViolationKind::WireWire]);
    let ok = Routes {
        nets: vec![
            path(0, &[[(0, 100), (300, 100)]]),
            path(1, &[[(50, 110), (250, 110)]]),
        ],
    };
    assert!(kinds(&w, &ok).is_empty());
}

#[test]
fn wires_of_two_signals_may_cross_at_right_angles() {
    let w = World {
        nets: vec![net("x.out", "y.in"), net("z.out", "q.in")],
        ..World::default()
    };
    let r = Routes {
        nets: vec![
            path(0, &[[(0, 100), (300, 100)]]),
            path(1, &[[(150, 0), (150, 300)]]),
        ],
    };
    assert!(kinds(&w, &r).is_empty());
}

#[test]
fn a_wire_ending_on_another_signal_breaks_the_rule() {
    let w = World {
        nets: vec![net("x.out", "y.in"), net("z.out", "q.in")],
        ..World::default()
    };
    let r = Routes {
        nets: vec![
            path(0, &[[(0, 100), (300, 100)]]),
            path(1, &[[(150, 0), (150, 100)]]),
        ],
    };
    assert_eq!(kinds(&w, &r), [ViolationKind::WireWire]);
}

#[test]
fn branches_of_one_signal_may_share_a_segment() {
    let w = World {
        nets: vec![net("x.out", "y.in")],
        ..World::default()
    };
    let r = Routes {
        nets: vec![path(
            0,
            &[
                [(0, 100), (300, 100)],
                [(100, 100), (300, 100)],
                [(150, 100), (150, 200)],
            ],
        )],
    };
    assert!(kinds(&w, &r).is_empty());
}

#[test]
fn an_unrouted_input_is_reported() {
    let w = World {
        nets: vec![net("x.out", "y.in")],
        ..World::default()
    };
    let mut p = path(0, &[]);
    p.broken = vec!["y.in".parse().unwrap()];
    let r = Routes { nets: vec![p] };
    assert_eq!(kinds(&w, &r), [ViolationKind::Broken]);
}
