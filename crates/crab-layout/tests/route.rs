//! Routing of the wires (specs/canvas-rules, task 6).

use std::path::PathBuf;
use std::time::Instant;

use crab_core::{Library, PortRef, Project};
use crab_layout::{
    route, violations, world, BoxItem, Net, PortPin, Rect, Sink, ViolationKind, World,
};

/// A fixed-seed generator, so every run sees the same sheets.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: i32) -> i32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i32::try_from((self.0 >> 33) % u64::try_from(n).unwrap()).unwrap()
    }
}

fn boxed(id: &str, x: i32, y: i32, w: i32, inputs: i32) -> BoxItem {
    let h = 20 + 20 * inputs.max(1) + 20;
    let mut ports: Vec<PortPin> = (0..inputs)
        .map(|i| PortPin {
            name: format!("in{i}"),
            output: false,
            at: (x, y + 30 + 20 * i),
        })
        .collect();
    ports.push(PortPin {
        name: "out".into(),
        output: true,
        at: (x + w, y + 30),
    });
    BoxItem {
        id: id.into(),
        sheet: 1,
        rect: Rect { x, y, w, h },
        ports,
    }
}

/// A random sheet: blocks on the grid at least 20 apart, each input fed at most once.
fn random_sheet(rng: &mut Lcg, size: i32) -> World {
    let mut blocks: Vec<BoxItem> = Vec::new();
    for i in 0..size {
        for _ in 0..50 {
            let b = boxed(
                &format!("b{i:03}"),
                rng.next(100) * 10,
                rng.next(70) * 10,
                [60, 80, 100][usize::try_from(rng.next(3)).unwrap()],
                1 + rng.next(3),
            );
            let r = b.rect;
            let clear = blocks.iter().all(|o| {
                let q = o.rect;
                (q.x - (r.x + r.w))
                    .max(r.x - (q.x + q.w))
                    .max((q.y - (r.y + r.h)).max(r.y - (q.y + q.h)))
                    >= 30
            });
            if clear {
                blocks.push(b);
                break;
            }
        }
    }
    let mut nets: Vec<Net> = Vec::new();
    let mut fed = std::collections::BTreeSet::new();
    for b in &blocks {
        let mut sinks = Vec::new();
        for _ in 0..rng.next(3) {
            let to =
                &blocks[usize::try_from(rng.next(i32::try_from(blocks.len()).unwrap())).unwrap()];
            let ins: Vec<&PortPin> = to.ports.iter().filter(|p| !p.output).collect();
            let p = ins[usize::try_from(rng.next(i32::try_from(ins.len()).unwrap())).unwrap()];
            let port = PortRef {
                block: to.id.clone(),
                port: p.name.clone(),
            };
            if fed.insert(port.clone()) {
                sinks.push(Sink {
                    port,
                    bend: None,
                    broken: false,
                });
            }
        }
        if !sinks.is_empty() {
            sinks.sort_by(|a, b| a.port.cmp(&b.port));
            nets.push(Net {
                from: PortRef {
                    block: b.id.clone(),
                    port: "out".into(),
                },
                sinks,
            });
        }
    }
    blocks.sort_by(|a, b| a.id.cmp(&b.id));
    World { blocks, nets }
}

#[test]
fn random_sheets_keep_every_clearance() {
    let mut rng = Lcg(2026);
    let (mut routed, mut broken) = (0, 0);
    for _ in 0..200 {
        let size = 4 + rng.next(10);
        let w = random_sheet(&mut rng, size);
        let r = route(&w);
        for v in violations(&w, &r) {
            assert_eq!(v.kind, ViolationKind::Broken, "{v:?}");
        }
        assert_eq!(route(&w), r, "the same sheet routes the same");
        let b: usize = r.nets.iter().map(|n| n.broken.len()).sum();
        broken += b;
        routed += w.nets.iter().map(|n| n.sinks.len()).sum::<usize>() - b;
    }
    eprintln!("routed {routed}, broken {broken}");
    assert!(broken * 20 < routed, "routed {routed}, broken {broken}");
}

#[test]
fn a_straight_link_is_one_segment() {
    let w = World {
        blocks: vec![boxed("a", 0, 0, 60, 1), boxed("b", 200, 0, 60, 1)],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: vec![Sink {
                port: "b.in0".parse().unwrap(),
                bend: None,
                broken: false,
            }],
        }],
    };
    let r = route(&w);
    assert_eq!(r.nets[0].segments, [[(60, 30), (200, 30)]]);
}

#[test]
fn a_single_wire_keeps_clear_leads_at_both_ports() {
    let w = World {
        blocks: vec![boxed("a", 200, 0, 60, 1), boxed("b", 0, 100, 60, 1)],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: vec![Sink {
                port: "b.in0".parse().unwrap(),
                bend: None,
                broken: false,
            }],
        }],
    };
    let r = route(&w);
    let n = &r.nets[0];
    assert!(violations(&w, &r).is_empty(), "{n:?}");
    let points = &n.branches[0].points;
    let [output, turn, .., approach, input] = points.as_slice() else {
        panic!("missing lead: {points:?}");
    };
    assert_eq!(turn.1, output.1);
    assert!(turn.0 - output.0 >= 20, "short output lead: {points:?}");
    assert_eq!(approach.1, input.1);
    assert!(input.0 - approach.0 >= 20, "short input lead: {points:?}");
}

#[test]
fn a_second_input_branches_off_the_trunk() {
    let w = World {
        blocks: vec![
            boxed("a", 0, 0, 60, 1),
            boxed("b", 200, 0, 60, 1),
            boxed("c", 200, 200, 60, 1),
        ],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: vec![
                Sink {
                    port: "b.in0".parse().unwrap(),
                    bend: None,
                    broken: false,
                },
                Sink {
                    port: "c.in0".parse().unwrap(),
                    bend: None,
                    broken: false,
                },
            ],
        }],
    };
    let r = route(&w);
    assert_eq!(r.nets[0].junctions.len(), 1, "{:?}", r.nets[0]);
    assert!(r.nets[0].broken.is_empty());
    assert!(violations(&w, &r).is_empty());
}

#[test]
fn a_fanout_leaves_the_output_straight_before_turning_back() {
    let w = World {
        blocks: vec![
            boxed("a", 200, 0, 60, 1),
            boxed("b", 0, 100, 60, 1),
            boxed("c", 20, 200, 60, 1),
        ],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: ["b.in0", "c.in0"]
                .map(|p| Sink {
                    port: p.parse().unwrap(),
                    bend: None,
                    broken: false,
                })
                .into(),
        }],
    };
    let r = route(&w);
    let n = &r.nets[0];
    assert!(violations(&w, &r).is_empty());
    let [output, bend, ..] = n.branches[0].points.as_slice() else {
        panic!("missing output lead");
    };
    assert_eq!(bend.1, output.1);
    assert!(bend.0 - output.0 >= 20, "{n:?}");
    assert!(n.junctions.iter().all(|&p| p != (270, 30)), "{n:?}");
}

#[test]
fn a_hand_set_bend_is_kept_when_it_is_clear() {
    let mut w = World {
        blocks: vec![boxed("a", 0, 0, 60, 1), boxed("b", 300, 100, 60, 1)],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: vec![Sink {
                port: "b.in0".parse().unwrap(),
                bend: Some(250),
                broken: false,
            }],
        }],
    };
    let r = route(&w);
    assert!(r.nets[0]
        .segments
        .iter()
        .any(|s| s[0].0 == 250 && s[1].0 == 250));
    w.nets[0].sinks[0].bend = Some(130);
    let r = route(&w);
    assert!(r.nets[0]
        .segments
        .iter()
        .any(|s| s[0].0 == 130 && s[1].0 == 130));
}

#[test]
fn pump_routes_without_breaks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, _) = Library::load(root.join("library")).unwrap();
    let p = Project::load(root.join("examples/pump")).unwrap();
    let w = world(&p, &lib);
    let r = route(&w);
    assert!(violations(&w, &r).is_empty(), "{:?}", violations(&w, &r));
}

#[test]
fn route_200() {
    let mut rng = Lcg(7);
    let mut w = World::default();
    // Ten sheets' worth of blocks on one big sheet.
    for k in 0..20 {
        let mut s = random_sheet(&mut rng, 10);
        for b in &mut s.blocks {
            let id = format!("s{k:02}{}", b.id);
            b.rect.x += (k % 5) * 1200;
            b.rect.y += (k / 5) * 900;
            for p in &mut b.ports {
                p.at.0 += (k % 5) * 1200;
                p.at.1 += (k / 5) * 900;
            }
            b.id = id;
        }
        for n in &mut s.nets {
            n.from.block = format!("s{k:02}{}", n.from.block);
            for sink in &mut n.sinks {
                sink.port.block = format!("s{k:02}{}", sink.port.block);
            }
        }
        w.blocks.extend(s.blocks);
        w.nets.extend(s.nets);
    }
    w.blocks.sort_by(|a, b| a.id.cmp(&b.id));
    w.nets.sort_by(|a, b| a.from.cmp(&b.from));
    let t = Instant::now();
    let r = route(&w);
    eprintln!(
        "route_200: {} blocks, {} nets, {:?}",
        w.blocks.len(),
        w.nets.len(),
        t.elapsed()
    );
    assert!(violations(&w, &r)
        .iter()
        .all(|v| v.kind == ViolationKind::Broken));
}

#[test]
fn every_routed_input_has_its_own_wire() {
    let w = World {
        blocks: vec![
            boxed("a", 0, 0, 60, 1),
            boxed("b", 200, 0, 60, 1),
            boxed("c", 200, 200, 60, 1),
        ],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: ["b.in0", "c.in0"]
                .map(|p| Sink {
                    port: p.parse().unwrap(),
                    bend: None,
                    broken: false,
                })
                .into(),
        }],
    };
    let r = route(&w);
    let n = &r.nets[0];
    assert_eq!(n.branches.len(), 2);
    for branch in &n.branches {
        let [.., bend, input] = branch.points.as_slice() else {
            panic!("missing input lead: {:?}", branch.points);
        };
        assert_eq!(bend.1, input.1, "{:?}", branch.points);
        assert!(input.0 - bend.0 >= 20, "{:?}", branch.points);
    }
    assert!(n.junctions.iter().all(|p| p.0 <= 180), "{n:?}");
    let first = &n.branches[0];
    assert_eq!(
        first.points.first(),
        Some(&(60, 30)),
        "starts at the output"
    );
    assert_eq!(first.points.last(), Some(&(200, 30)), "ends at the input");
    let second = &n.branches[1];
    assert_eq!(second.points.last(), Some(&(200, 230)), "ends at its input");
    assert!(
        n.junctions.contains(&second.points[0]),
        "starts at the junction"
    );
}

/// A block put far away does not make the router take gigabytes: its links are reported
/// unrouted instead (specs/canvas-rules, review).
#[test]
fn a_huge_sheet_is_not_routed() {
    let w = World {
        blocks: vec![boxed("a", 0, 0, 60, 1), boxed("b", 400_000, 300_000, 60, 1)],
        nets: vec![Net {
            from: "a.out".parse().unwrap(),
            sinks: vec![Sink {
                port: "b.in0".parse().unwrap(),
                bend: None,
                broken: false,
            }],
        }],
    };
    let t = Instant::now();
    let r = route(&w);
    assert_eq!(r.nets[0].broken.len(), 1);
    assert!(t.elapsed().as_secs() < 2);
}
