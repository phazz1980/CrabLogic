//! Orthogonal wires on the grid: A* around blocks inflated by `CLEAR_WIRE`; wires of other
//! signals are passed only straight across; each next input of a signal joins the laid trunk.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::check::{Branch, NetPath, Routes};
use crate::world::{Sink, World};
use crate::{CLEAR_WIRE, GRID};

/// Free room around the blocks of a sheet for wires to go round them.
const MARGIN: i32 = 10 * GRID;
/// Largest grid a sheet is routed on (≈ 10 000 × 10 000 px, some 60 MB of scratch): a block
/// put far away must not make the router take gigabytes; its links are reported unrouted.
const MAX_NODES: usize = 1_000_000;
const STEP: u32 = 1;
const TURN: u32 = 4;
const CROSS: u32 = 2;

/// What a node of the grid holds: nothing, a wire passing along x or along y, or a wire end,
/// bend, junction or crossing that nothing else may touch.
const FREE: u8 = 0;
const ALONG_X: u8 = 1;
const ALONG_Y: u8 = 2;
const FULL: u8 = 3;

const NOBODY: u32 = u32::MAX;
/// Two signals cross here: nobody may join or bend at it.
const CROSSED: u32 = u32::MAX - 1;

/// +x, -x, +y, -y; the opposite of `d` is `d ^ 1`.
const DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Wires of every net of the canvas, in the order of [`World::nets`].
pub fn route(world: &World) -> Routes {
    let mut sheets: Vec<u32> = world.blocks.iter().map(|b| b.sheet).collect();
    sheets.sort_unstable();
    sheets.dedup();
    let mut nets: Vec<NetPath> = (0..world.nets.len())
        .map(|net| NetPath {
            net,
            ..NetPath::default()
        })
        .collect();
    for sheet in sheets {
        let ids: Vec<usize> = (0..world.nets.len())
            .filter(|&i| {
                world
                    .block(&world.nets[i].from.block)
                    .is_some_and(|b| b.sheet == sheet)
            })
            .collect();
        let Some(mut g) = Grid::new(world, sheet, &ids) else {
            for &i in &ids {
                nets[i].broken = world.nets[i]
                    .sinks
                    .iter()
                    .filter(|s| !s.broken)
                    .map(|s| s.port.clone())
                    .collect();
            }
            continue;
        };
        for &i in &ids {
            g.reserve(world, i);
        }
        for &i in &ids {
            nets[i] = g.route_net(world, i);
        }
    }
    Routes { nets }
}

enum Goal {
    Node(usize),
    Tree,
}

struct Grid {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    wall: Vec<bool>,
    occ: Vec<u8>,
    owner: Vec<u32>,
    /// `net + 1` of the trunk the node belongs to.
    tree: Vec<u32>,
    /// Bounding box of the current net's trunk, grid nodes.
    tree_box: (usize, usize, usize, usize),
    tree_empty: bool,
    // A* scratch, reused between searches (`seen` holds the search number).
    dist: Vec<u32>,
    prev: Vec<u32>,
    seen: Vec<u32>,
    search: u32,
}

fn snap(v: i32) -> i32 {
    (v + GRID / 2).div_euclid(GRID) * GRID
}

impl Grid {
    fn new(world: &World, sheet: u32, ids: &[usize]) -> Option<Self> {
        let mut lo = (i32::MAX, i32::MAX);
        let mut hi = (i32::MIN, i32::MIN);
        for b in world.blocks.iter().filter(|b| b.sheet == sheet) {
            lo = (lo.0.min(b.rect.x), lo.1.min(b.rect.y));
            hi = (hi.0.max(b.rect.x + b.rect.w), hi.1.max(b.rect.y + b.rect.h));
        }
        for &i in ids {
            for s in &world.nets[i].sinks {
                if let Some(x) = s.bend {
                    lo.0 = lo.0.min(x);
                    hi.0 = hi.0.max(x);
                }
            }
        }
        let x0 = lo.0.saturating_sub(MARGIN).div_euclid(GRID) * GRID;
        let y0 = lo.1.saturating_sub(MARGIN).div_euclid(GRID) * GRID;
        // Extent in i64: a block far out must not overflow, only exceed MAX_NODES.
        let span = |hi: i32, lo: i32| {
            usize::try_from(
                (i64::from(hi) + i64::from(MARGIN) - i64::from(lo)) / i64::from(GRID) + 2,
            )
            .unwrap_or(usize::MAX)
        };
        let (w, h) = (span(hi.0, x0), span(hi.1, y0));
        let n = w.checked_mul(h).filter(|&n| n <= MAX_NODES)?;
        let mut g = Grid {
            x0,
            y0,
            w,
            h,
            wall: vec![false; n],
            occ: vec![FREE; n],
            owner: vec![NOBODY; n],
            tree: vec![0; n],
            tree_box: (0, 0, 0, 0),
            tree_empty: true,
            dist: vec![0; n * 4],
            prev: vec![0; n * 4],
            seen: vec![0; n * 4],
            search: 0,
        };
        for b in world.blocks.iter().filter(|b| b.sheet == sheet) {
            let r = b.rect;
            // Nodes closer than CLEAR_WIRE to the block (its edge included).
            let (gx0, gy0) = g.cell(r.x - CLEAR_WIRE + 1, r.y - CLEAR_WIRE + 1, true);
            let (gx1, gy1) = g.cell(
                r.x + r.w + CLEAR_WIRE - 1,
                r.y + r.h + CLEAR_WIRE - 1,
                false,
            );
            for y in gy0..=gy1 {
                for x in gx0..=gx1 {
                    g.wall[y * w + x] = true;
                }
            }
        }
        Some(g)
    }

    /// Grid column and row of a canvas point, rounded up or down, clamped to the grid.
    fn cell(&self, x: i32, y: i32, up: bool) -> (usize, usize) {
        let f = |v: i32, o: i32, n: usize| {
            let d = v - o;
            let k = if up {
                (d + GRID - 1).div_euclid(GRID)
            } else {
                d.div_euclid(GRID)
            };
            usize::try_from(k.max(0)).unwrap_or(0).min(n - 1)
        };
        (f(x, self.x0, self.w), f(y, self.y0, self.h))
    }

    fn node(&self, (x, y): (i32, i32)) -> Option<usize> {
        let (dx, dy) = (x - self.x0, y - self.y0);
        if dx < 0 || dy < 0 || dx % GRID != 0 || dy % GRID != 0 {
            return None;
        }
        let (cx, cy) = (
            usize::try_from(dx / GRID).ok()?,
            usize::try_from(dy / GRID).ok()?,
        );
        (cx < self.w && cy < self.h).then_some(cy * self.w + cx)
    }

    fn point(&self, n: usize) -> (i32, i32) {
        let (cx, cy) = (n % self.w, n / self.w);
        (
            self.x0 + i32::try_from(cx).unwrap_or(0) * GRID,
            self.y0 + i32::try_from(cy).unwrap_or(0) * GRID,
        )
    }

    fn neighbour(&self, n: usize, d: usize) -> Option<usize> {
        let (cx, cy) = (n % self.w, n / self.w);
        let (dx, dy) = DIRS[d];
        let x = cx.checked_add_signed(dx as isize)?;
        let y = cy.checked_add_signed(dy as isize)?;
        (x < self.w && y < self.h).then_some(y * self.w + x)
    }

    /// The node one grid step out of a port: the wire leaves an output to the right and enters
    /// an input from the left.
    fn stub(&self, port: (i32, i32), output: bool) -> Option<usize> {
        let x = snap(port.0) + if output { GRID } else { -GRID };
        self.node((x, snap(port.1)))
    }

    /// Keeps the port stubs of a net for it, so earlier nets do not wall them off.
    fn reserve(&mut self, world: &World, i: usize) {
        let net = &world.nets[i];
        let ends = world
            .port(&net.from, true)
            .map(|p| (p, true))
            .into_iter()
            .chain(
                net.sinks
                    .iter()
                    .filter(|s| !s.broken)
                    .filter_map(|s| world.port(&s.port, false).map(|p| (p, false))),
            );
        let tag = u32::try_from(i).unwrap_or(NOBODY);
        for (p, output) in ends.collect::<Vec<_>>() {
            if let Some(n) = self.stub(p, output) {
                if self.owner[n] == NOBODY && !self.wall[n] {
                    self.owner[n] = tag;
                    self.occ[n] = FULL;
                }
            }
        }
    }

    fn route_net(&mut self, world: &World, i: usize) -> NetPath {
        let net = &world.nets[i];
        let mut path = NetPath {
            net: i,
            ..NetPath::default()
        };
        let tag = u32::try_from(i).unwrap_or(NOBODY);
        self.tree_empty = true;
        let mut todo: Vec<(&Sink, (i32, i32))> = Vec::new();
        for s in net.sinks.iter().filter(|s| !s.broken) {
            match world.port(&s.port, false) {
                Some(p) => todo.push((s, p)),
                None => path.broken.push(s.port.clone()),
            }
        }
        let src = world.port(&net.from, true);
        let start = src
            .and_then(|p| self.stub(p, true))
            .filter(|&n| self.owner[n] == tag);
        let (Some(src), Some(start)) = (src, start) else {
            path.broken
                .extend(todo.into_iter().map(|(s, _)| s.port.clone()));
            return path;
        };
        let sp = self.point(start);
        todo.sort_by_key(|(_, p)| (p.0 - sp.0).abs() + (p.1 - sp.1).abs());
        // Do not join a fan-out immediately next to either kind of port.
        let port_stubs: Vec<_> = std::iter::once(start)
            .chain(todo.iter().filter_map(|(_, p)| self.stub(*p, false)))
            .collect();
        let prefer_lead = port_stubs.len() > 2;
        let mut first = true;
        for (sink, p) in todo {
            let end = self.stub(p, false).filter(|&n| self.owner[n] == tag);
            let Some(end) = end else {
                path.broken.push(sink.port.clone());
                continue;
            };
            let nodes = if first {
                sink.bend
                    .and_then(|x| self.walk(tag, start, end, snap(x)))
                    .or_else(|| {
                        self.search_with_lead(
                            tag,
                            start,
                            0,
                            &Goal::Node(end),
                            prefer_lead,
                            &port_stubs,
                        )
                    })
            } else {
                self.search_with_lead(tag, end, 1, &Goal::Tree, prefer_lead, &port_stubs)
            };
            let Some(nodes) = nodes else {
                path.broken.push(sink.port.clone());
                continue;
            };
            let seg_before = path.segments.len();
            let mut pts = Vec::with_capacity(nodes.len() + 4);
            if first {
                pts.extend(jog(src));
                pts.extend(nodes.iter().map(|&n| self.point(n)));
                pts.extend(jog(p).into_iter().rev());
            } else {
                pts.extend(jog(p));
                pts.extend(nodes.iter().map(|&n| self.point(n)));
                path.junctions
                    .push(self.point(*nodes.last().unwrap_or(&end)));
            }
            self.lay(tag, &pts, &mut path);
            let mut corners = path.segments[seg_before..]
                .iter()
                .map(|s| s[0])
                .collect::<Vec<_>>();
            corners.extend(path.segments.last().map(|s| s[1]));
            // The first wire runs output → input; a branch is laid input → trunk, so turn it.
            if !first {
                corners.reverse();
            }
            path.branches.push(Branch {
                to: sink.port.clone(),
                points: corners,
            });
            first = false;
        }
        path
    }

    /// The hand-set route: out of the output, along x to the bend column, along y, then into
    /// the input; `None` when it touches anything.
    fn walk(&self, tag: u32, start: usize, end: usize, bend: i32) -> Option<Vec<usize>> {
        let (a, b) = (self.point(start), self.point(end));
        let corners = [(bend, a.1), (bend, b.1), b];
        let mut nodes = vec![start];
        let (mut n, mut d) = (start, 0);
        for c in corners {
            while self.point(n) != c {
                let p = self.point(n);
                let e = if c.0 > p.0 {
                    0
                } else if c.0 < p.0 {
                    1
                } else if c.1 > p.1 {
                    2
                } else {
                    3
                };
                let m = self.neighbour(n, e)?;
                let goal = m == end;
                self.step(tag, n, d, e, m, goal)?;
                nodes.push(m);
                (n, d) = (m, e);
            }
        }
        // The wire enters the input along +x.
        (d == 0).then_some(nodes)
    }

    /// The cost of going from `n` (entered along `d`) to its neighbour `m` along `e`, or `None`
    /// when that breaks a rule.
    fn step(&self, tag: u32, n: usize, d: usize, e: usize, m: usize, goal: bool) -> Option<u32> {
        if e == d ^ 1 {
            return None;
        }
        let crossing_here = self.owner[n] != tag
            && self.owner[n] != NOBODY
            && matches!(self.occ[n], ALONG_X | ALONG_Y);
        if crossing_here && e != d {
            return None;
        }
        let turn = if e == d { 0 } else { TURN };
        if goal {
            return Some(STEP + turn);
        }
        if self.wall[m] {
            return None;
        }
        let o = self.owner[m];
        let cost = if o == NOBODY || (o == tag && self.tree[m] != tag + 1) {
            STEP
        } else if o != tag
            && o != CROSSED
            && ((self.occ[m] == ALONG_X && e >= 2) || (self.occ[m] == ALONG_Y && e < 2))
        {
            STEP + CROSS
        } else {
            return None;
        };
        Some(cost + turn)
    }

    fn is_goal(&self, tag: u32, m: usize, goal: &Goal) -> bool {
        match goal {
            Goal::Node(g) => m == *g,
            Goal::Tree => self.tree[m] == tag + 1 && self.owner[m] != CROSSED && !self.wall[m],
        }
    }

    fn heuristic(&self, m: usize, goal: &Goal) -> u32 {
        let (x, y) = (m % self.w, m / self.w);
        let (x0, y0, x1, y1) = match goal {
            Goal::Node(g) => (g % self.w, g / self.w, g % self.w, g / self.w),
            Goal::Tree => self.tree_box,
        };
        let dx = x0.saturating_sub(x) + x.saturating_sub(x1);
        let dy = y0.saturating_sub(y) + y.saturating_sub(y1);
        u32::try_from(dx + dy).unwrap_or(u32::MAX)
    }

    /// A* over (node, direction), ties broken by node and direction so the result never
    /// depends on anything but the canvas.
    fn search_with_lead(
        &mut self,
        tag: u32,
        start: usize,
        dir: usize,
        goal: &Goal,
        prefer_lead: bool,
        stubs: &[usize],
    ) -> Option<Vec<usize>> {
        if prefer_lead {
            if let Some(path) = self.search(tag, start, dir, goal, Some(stubs)) {
                return Some(path);
            }
        }
        self.search(tag, start, dir, goal, None)
    }

    fn search(
        &mut self,
        tag: u32,
        start: usize,
        dir: usize,
        goal: &Goal,
        lead: Option<&[usize]>,
    ) -> Option<Vec<usize>> {
        let reaches = |grid: &Self, node| {
            grid.is_goal(tag, node, goal)
                && !(matches!(goal, Goal::Tree) && lead.is_some_and(|stubs| stubs.contains(&node)))
        };
        self.search += 1;
        let stamp = self.search;
        let s0 = start * 4 + dir;
        self.seen[s0] = stamp;
        self.dist[s0] = 0;
        self.prev[s0] = u32::MAX;
        let mut open = BinaryHeap::new();
        open.push(Reverse((self.heuristic(start, goal), 0u32, s0)));
        while let Some(Reverse((_, g, s))) = open.pop() {
            if g > self.dist[s] {
                continue;
            }
            let (n, d) = (s / 4, s % 4);
            if s != s0 && reaches(self, n) {
                let mut nodes = Vec::new();
                let mut k = s;
                loop {
                    nodes.push(k / 4);
                    let p = self.prev[k];
                    if p == u32::MAX {
                        break;
                    }
                    k = p as usize;
                }
                nodes.reverse();
                return Some(nodes);
            }
            for e in 0..4 {
                let Some(m) = self.neighbour(n, e) else {
                    continue;
                };
                let at_goal = reaches(self, m);
                // One additional horizontal step at either port. A branch is
                // searched backwards, from its input to the existing trunk.
                let turns_at_start = s == s0 && e != dir;
                let turns_into_input = matches!(goal, Goal::Node(_)) && at_goal && e != 0;
                if lead.is_some() && (turns_at_start || turns_into_input) {
                    continue;
                }
                let Some(c) = self.step(tag, n, d, e, m, at_goal) else {
                    continue;
                };
                let t = m * 4 + e;
                let ng = g + c;
                if self.seen[t] != stamp || ng < self.dist[t] {
                    self.seen[t] = stamp;
                    self.dist[t] = ng;
                    self.prev[t] = u32::try_from(s).unwrap_or(u32::MAX);
                    open.push(Reverse((ng + self.heuristic(m, goal), ng, t)));
                }
            }
        }
        None
    }

    /// Adds the polyline to the net's path and marks its nodes taken.
    fn lay(&mut self, tag: u32, pts: &[(i32, i32)], path: &mut NetPath) {
        let mut corners: Vec<(i32, i32)> = Vec::with_capacity(pts.len());
        for &p in pts {
            if corners.last() == Some(&p) {
                continue;
            }
            if corners.len() >= 2 {
                let (a, b) = (corners[corners.len() - 2], corners[corners.len() - 1]);
                if (a.0 == b.0 && b.0 == p.0) || (a.1 == b.1 && b.1 == p.1) {
                    corners.pop();
                }
            }
            corners.push(p);
        }
        for s in corners.windows(2) {
            let (a, b) = (s[0], s[1]);
            path.segments.push([a, b]);
            let kind = if a.1 == b.1 { ALONG_X } else { ALONG_Y };
            let len = (b.0 - a.0).abs().max((b.1 - a.1).abs()) / GRID;
            let (sx, sy) = ((b.0 - a.0).signum() * GRID, (b.1 - a.1).signum() * GRID);
            for k in 0..=len {
                let Some(n) = self.node((a.0 + sx * k, a.1 + sy * k)) else {
                    continue;
                };
                let end = k == 0 || k == len;
                self.occ[n] = if end || (self.occ[n] != FREE && self.occ[n] != kind) {
                    FULL
                } else {
                    kind
                };
                self.owner[n] = if self.owner[n] == NOBODY || self.owner[n] == tag {
                    tag
                } else {
                    CROSSED
                };
                if self.tree[n] != tag + 1 {
                    let (cx, cy) = (n % self.w, n / self.w);
                    self.tree_box = if std::mem::take(&mut self.tree_empty) {
                        (cx, cy, cx, cy)
                    } else {
                        let b = self.tree_box;
                        (b.0.min(cx), b.1.min(cy), b.2.max(cx), b.3.max(cy))
                    };
                    self.tree[n] = tag + 1;
                }
            }
        }
    }
}

/// From a port that may lie off the grid to the nearest grid node.
fn jog(p: (i32, i32)) -> [(i32, i32); 3] {
    [p, (snap(p.0), p.1), (snap(p.0), snap(p.1))]
}
