//! Clearances: blocks keep apart, wires keep off foreign blocks and off wires of other signals
//! (they may only cross them at right angles).

use crab_core::{DiagKind, Diagnostic, Severity};
use serde::{Deserialize, Serialize};

use crate::world::{Rect, World};
use crate::{CLEAR_BLOCK, CLEAR_LINES, CLEAR_WIRE};

/// A horizontal or vertical piece of a wire, canvas px.
pub type Segment = [(i32, i32); 2];

/// The drawn wires of one net.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetPath {
    /// Index into [`World::nets`].
    pub net: usize,
    pub segments: Vec<Segment>,
    /// Points where a branch leaves the trunk (drawn as dots).
    pub junctions: Vec<(i32, i32)>,
    /// Inputs no route could reach with the clearances kept.
    pub broken: Vec<crab_core::PortRef>,
    /// The wire of each routed input, corner to corner: from the output for the first input,
    /// from the trunk (a junction) for the others.
    #[serde(default)]
    pub branches: Vec<Branch>,
}

/// The drawn wire of one input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub to: crab_core::PortRef,
    pub points: Vec<(i32, i32)>,
}

/// The wires of the whole canvas.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routes {
    pub nets: Vec<NetPath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViolationKind {
    BlockBlock,
    WireBlock,
    WireWire,
    Broken,
}

/// One broken rule: the blocks or inputs it is about and where on the canvas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
    pub kind: ViolationKind,
    pub a: String,
    pub b: Option<String>,
    pub at: (i32, i32),
}

/// Every broken clearance of the canvas, in a fixed order.
pub fn violations(world: &World, routes: &Routes) -> Vec<Violation> {
    let mut out = Vec::new();
    for (i, a) in world.blocks.iter().enumerate() {
        for b in &world.blocks[i + 1..] {
            if a.sheet == b.sheet && gap(a.rect, b.rect) < CLEAR_BLOCK {
                out.push(Violation {
                    kind: ViolationKind::BlockBlock,
                    a: a.id.clone(),
                    b: Some(b.id.clone()),
                    at: (a.rect.x, a.rect.y),
                });
            }
        }
    }
    for path in &routes.nets {
        let net = world.nets.get(path.net);
        let own = |id: &str| {
            net.is_some_and(|n| n.from.block == id || n.sinks.iter().any(|s| s.port.block == id))
        };
        for s in &path.segments {
            let r = seg_rect(*s);
            for b in &world.blocks {
                let bad = if own(&b.id) {
                    inside(r, b.rect)
                } else {
                    gap(r, b.rect) < CLEAR_WIRE
                };
                if bad {
                    out.push(Violation {
                        kind: ViolationKind::WireBlock,
                        a: b.id.clone(),
                        b: net.map(|n| n.from.to_string()),
                        at: s[0],
                    });
                }
            }
        }
        for port in &path.broken {
            out.push(Violation {
                kind: ViolationKind::Broken,
                a: port.to_string(),
                b: None,
                at: world.port(port, false).unwrap_or_default(),
            });
        }
    }
    for (i, p) in routes.nets.iter().enumerate() {
        for q in &routes.nets[i + 1..] {
            for s in &p.segments {
                for t in &q.segments {
                    let (rs, rt) = (seg_rect(*s), seg_rect(*t));
                    if gap(rs, rt) < CLEAR_LINES && !crosses(rs, rt) {
                        out.push(Violation {
                            kind: ViolationKind::WireWire,
                            a: net_name(world, p.net),
                            b: Some(net_name(world, q.net)),
                            at: s[0],
                        });
                    }
                }
            }
        }
    }
    out
}

fn net_name(world: &World, net: usize) -> String {
    world
        .nets
        .get(net)
        .map_or_else(String::new, |n| n.from.to_string())
}

/// The segment as a rectangle of zero width or height.
fn seg_rect([(x0, y0), (x1, y1)]: Segment) -> Rect {
    Rect {
        x: x0.min(x1),
        y: y0.min(y1),
        w: (x1 - x0).abs(),
        h: (y1 - y0).abs(),
    }
}

/// Gap between two rectangles along the axis where they are farthest apart; negative when they
/// overlap.
fn gap(a: Rect, b: Rect) -> i32 {
    let gx = (b.x - (a.x + a.w)).max(a.x - (b.x + b.w));
    let gy = (b.y - (a.y + a.h)).max(a.y - (b.y + b.h));
    gx.max(gy)
}

/// `r` reaches into the inside of `b` (touching its edge is fine).
fn inside(r: Rect, b: Rect) -> bool {
    r.x < b.x + b.w && r.x + r.w > b.x && r.y < b.y + b.h && r.y + r.h > b.y
}

/// A horizontal and a vertical segment crossing each other away from both their ends.
fn crosses(a: Rect, b: Rect) -> bool {
    let (h, v) = match (a.h == 0, b.h == 0) {
        (true, false) => (a, b),
        (false, true) => (b, a),
        _ => return false,
    };
    v.w == 0 && h.x < v.x && v.x < h.x + h.w && v.y < h.y && h.y < v.y + v.h
}

/// Broken clearances of the project as warnings of its check, one per pair.
pub fn check_geometry(project: &crab_core::Project, lib: &crab_core::Library) -> Vec<Diagnostic> {
    let world = crate::world(project, lib);
    let routes = crate::route(&world);
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for v in violations(&world, &routes) {
        if !seen.insert((v.kind as u8, v.a.clone(), v.b.clone())) {
            continue;
        }
        let other = v.b.as_deref().unwrap_or("");
        let (block, message) = match v.kind {
            ViolationKind::BlockBlock => (
                v.a.clone(),
                format!(
                    "блоки «{}» и «{other}» ближе {CLEAR_BLOCK} px друг к другу — разложите \
                     лист («Разложить без наложений»)",
                    v.a
                ),
            ),
            ViolationKind::WireBlock => (
                v.a.clone(),
                format!(
                    "связь от «{other}» проходит ближе {CLEAR_WIRE} px к блоку «{}»",
                    v.a
                ),
            ),
            ViolationKind::WireWire => (
                v.a.split('.').next().unwrap_or("").to_owned(),
                format!(
                    "связи от «{}» и от «{other}» касаются или идут ближе {CLEAR_LINES} px",
                    v.a
                ),
            ),
            ViolationKind::Broken => (
                v.a.split('.').next().unwrap_or("").to_owned(),
                format!(
                    "ко входу «{}» не провести связь с нужными зазорами — раздвиньте блоки",
                    v.a
                ),
            ),
        };
        out.push(Diagnostic {
            kind: DiagKind::Geometry,
            severity: Severity::Warning,
            block: Some(block),
            link: None,
            message,
        });
    }
    out
}
