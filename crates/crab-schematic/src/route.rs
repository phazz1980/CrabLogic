//! Orthogonal routes of the wires between two ports (`specs/panel-editor`, task 4), and the
//! routes of the wires that are bent at points (`specs/panel-wire-point`).

use crate::scene::Dir;

/// Grid the middle segment of a route lies on: half a module, 5 units.
const GRID: f32 = 5.0;

/// Length of the short stub a wire leaves a terminal with: 3.5 mm.
const STUB: f32 = 14.0;

/// A route and the place of the number of the wire.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub points: Vec<(f32, f32)>,
    /// Where the number of the wire stands (the number runs left of it).
    pub label: (f32, f32),
}

/// How far the crossing of wire `k` of `n` that run side by side is moved so that the wires do not
/// lie on each other: when the wires go to the right the rightmost turns first (highest), when
/// to the left the leftmost does, so no two of them cross.
pub fn stagger(k: usize, n: usize, dx: f32) -> f32 {
    if n < 2 || dx.abs() < 0.01 {
        return 0.0;
    }
    let rank = if dx > 0.0 { n - 1 - k } else { k };
    (rank as f32 - ((n - 1) / 2) as f32) * GRID
}

/// How far above a horizontal wire its number stands.
const LABEL_LIFT: f32 = 7.0;

/// The place of the number of a route: the middle of its longest horizontal segment, or of its
/// longest segment when it has none.
pub fn label_at(points: &[(f32, f32)]) -> (f32, f32) {
    let segments = || points.windows(2).map(|w| (w[0], w[1]));
    let length = |(a, b): ((f32, f32), (f32, f32))| (a.0 - b.0).abs() + (a.1 - b.1).abs();
    let horizontal = segments()
        .filter(|(a, b)| (a.1 - b.1).abs() < 0.01)
        .max_by(|s, t| length(*s).total_cmp(&length(*t)))
        .filter(|s| length(*s) > 0.01);
    // A number on a horizontal run stands above the wire, not on it.
    let lift = if horizontal.is_some() {
        LABEL_LIFT
    } else {
        0.0
    };
    let (a, b) = horizontal
        .or_else(|| segments().max_by(|s, t| length(*s).total_cmp(&length(*t))))
        .unwrap_or(((0.0, 0.0), (0.0, 0.0)));
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0 - lift)
}

/// Drops the points that lie in the middle of a straight run, and the repeated ones.
pub(crate) fn corners(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let same = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01;
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last().is_some_and(|&q| same(p, q)) {
            continue;
        }
        // Axis-aligned runs only: `r` is in the middle of a straight run when `q`, `r`, `p` share
        // a line.
        while out.len() >= 2 {
            let (q, r) = (out[out.len() - 2], out[out.len() - 1]);
            let straight = ((q.0 - r.0).abs() < 0.01 && (r.0 - p.0).abs() < 0.01)
                || ((q.1 - r.1).abs() < 0.01 && (r.1 - p.1).abs() < 0.01);
            if !straight {
                break;
            }
            out.pop();
        }
        out.push(p);
    }
    out
}

/// Whether a direction is along the y axis.
fn vertical(d: Dir) -> bool {
    matches!(d, Dir::Up | Dir::Down)
}

/// The point `p` moved one stub in the direction `d`.
fn step((x, y): (f32, f32), d: Dir) -> (f32, f32) {
    match d {
        Dir::Up => (x, y - STUB),
        Dir::Down => (x, y + STUB),
        Dir::Left => (x - STUB, y),
        Dir::Right => (x + STUB, y),
    }
}

/// The orthogonal route from terminal `a` to terminal `b` through the points, in order. Each
/// point is entered horizontally and left vertically (the corner stands in the point). The first
/// segment leaves `a` along its direction when the next node lies ahead of it, else across; the
/// last one enters `b` along its direction when the node before lies behind it, else across.
pub fn through(
    a: ((f32, f32), Dir),
    b: ((f32, f32), Dir),
    points: &[(f32, f32)],
) -> Vec<(f32, f32)> {
    let ((a_pt, da), (b_pt, db)) = (a, b);
    let a_out = step(a_pt, da);
    let b_out = step(b_pt, db);
    let mut nodes = vec![a_out];
    nodes.extend_from_slice(points);
    nodes.push(b_out);
    let mut out = vec![a_pt, a_out];
    let last = nodes.len() - 1;
    for i in 0..last {
        let (p, q) = (nodes[i], nodes[i + 1]);
        // Along the direction of `a`: the first segment, when `q` lies ahead.
        let first_v = if i == 0 {
            let ahead = match da {
                Dir::Down => q.1 >= p.1,
                Dir::Up => q.1 <= p.1,
                Dir::Right => q.0 >= p.0,
                Dir::Left => q.0 <= p.0,
            };
            if ahead {
                vertical(da)
            } else {
                !vertical(da)
            }
        } else {
            true
        };
        // Along the direction of `b`: the last segment, when `p` lies behind `b_out` in the way
        // the wire comes into `b`.
        let last_v = if i + 1 == last {
            let behind = match db {
                Dir::Up => p.1 <= q.1,
                Dir::Down => p.1 >= q.1,
                Dir::Left => p.0 <= q.0,
                Dir::Right => p.0 >= q.0,
            };
            if behind {
                vertical(db)
            } else {
                !vertical(db)
            }
        } else {
            false
        };
        match (first_v, last_v) {
            (true, false) => out.push((p.0, q.1)),
            (false, true) => out.push((q.0, p.1)),
            (true, true) if (p.0 - q.0).abs() > 0.01 => {
                let my = (p.1 + q.1) / 2.0;
                out.extend([(p.0, my), (q.0, my)]);
            }
            (false, false) if (p.1 - q.1).abs() > 0.01 => {
                let mx = (p.0 + q.0) / 2.0;
                out.extend([(mx, p.1), (mx, q.1)]);
            }
            _ => {}
        }
        out.push(q);
    }
    out.push(b_pt);
    corners(&out)
}

/// The route of a wire that leaves `from` downwards and arrives at `to` from above, through the
/// points of the wire (`points`, none when the wire is not bent by hand). Without points: a
/// straight line on one vertical, else down, across midway on the grid (moved by `stagger`) and
/// down again.
pub fn drop(from: (f32, f32), to: (f32, f32), stagger: f32, points: &[(f32, f32)]) -> Route {
    if !points.is_empty() {
        let points = through((from, Dir::Down), (to, Dir::Up), points);
        return Route {
            label: label_at(&points),
            points,
        };
    }
    if (from.0 - to.0).abs() < 0.01 {
        return Route {
            points: vec![from, to],
            label: (to.0, (from.1 + to.1) / 2.0),
        };
    }
    let middle = ((from.1 + to.1) / 2.0 / GRID).round() * GRID + stagger;
    Route {
        points: vec![from, (from.0, middle), (to.0, middle), to],
        label: (to.0, (middle + to.1) / 2.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every segment of the route is horizontal or vertical.
    fn orthogonal(points: &[(f32, f32)]) {
        for w in points.windows(2) {
            assert!(
                (w[0].0 - w[1].0).abs() < 0.01 || (w[0].1 - w[1].1).abs() < 0.01,
                "not orthogonal: {points:?}"
            );
        }
    }

    #[test]
    fn side_by_side_wires_cross_at_different_heights() {
        let right: Vec<f32> = (0..3).map(|k| stagger(k, 3, 20.0)).collect();
        assert_eq!(right, vec![5.0, 0.0, -5.0]);
        let left: Vec<f32> = (0..3).map(|k| stagger(k, 3, -20.0)).collect();
        assert_eq!(left, vec![-5.0, 0.0, 5.0]);
        assert_eq!(stagger(0, 1, 20.0), 0.0);
        assert_eq!(stagger(1, 3, 0.0), 0.0);
    }

    #[test]
    fn one_vertical_is_a_straight_line() {
        let r = drop((100.0, 10.0), (100.0, 90.0), 0.0, &[]);
        assert_eq!(r.points, vec![(100.0, 10.0), (100.0, 90.0)]);
        assert_eq!(r.label, (100.0, 50.0));
    }

    #[test]
    fn two_verticals_are_joined_across_midway_on_the_grid() {
        let r = drop((100.0, 10.0), (140.0, 93.0), 0.0, &[]);
        assert_eq!(
            r.points,
            vec![(100.0, 10.0), (100.0, 50.0), (140.0, 50.0), (140.0, 93.0)]
        );
        assert_eq!(r.label, (140.0, 71.5));
    }

    #[test]
    fn a_wire_without_points_is_a_plain_route() {
        let a = ((100.0, 10.0), Dir::Down);
        let b = ((140.0, 93.0), Dir::Up);
        let r = through(a, b, &[]);
        orthogonal(&r);
        assert_eq!(r.first(), Some(&(100.0, 10.0)));
        assert_eq!(r.last(), Some(&(140.0, 93.0)));
        // The stub leaves the terminal downwards; the vertical runs on from it.
        assert_eq!((r[1].0, r[1].1 > 10.0), (100.0, true));
        assert_eq!(r[r.len() - 2].0, 140.0);
    }

    #[test]
    fn a_wire_through_one_point_passes_it_and_leaves_along_its_terminal() {
        let a = ((100.0, 10.0), Dir::Down);
        let b = ((140.0, 93.0), Dir::Up);
        let r = through(a, b, &[(60.0, 40.0)]);
        orthogonal(&r);
        assert!(r.contains(&(60.0, 40.0)), "{r:?}");
        // The first segment goes down from the terminal, as the terminal faces.
        assert_eq!((r[1].0, r[1].1 > 10.0), (100.0, true), "{r:?}");
    }

    #[test]
    fn a_point_above_the_terminal_is_reached_across_from_it() {
        let a = ((100.0, 10.0), Dir::Down);
        let b = ((140.0, 93.0), Dir::Up);
        let r = through(a, b, &[(60.0, 0.0)]);
        orthogonal(&r);
        assert!(r.contains(&(60.0, 0.0)), "{r:?}");
        assert_eq!((r[1].0, r[1].1 > 10.0), (100.0, true), "{r:?}");
    }

    #[test]
    fn two_points_are_passed_in_order() {
        let a = ((100.0, 10.0), Dir::Down);
        let b = ((140.0, 93.0), Dir::Up);
        let r = through(a, b, &[(60.0, 40.0), (180.0, 60.0)]);
        orthogonal(&r);
        let at = |p: (f32, f32)| r.iter().position(|&q| q == p).expect("point on the route");
        assert!(at((60.0, 40.0)) < at((180.0, 60.0)));
    }

    #[test]
    fn a_terminal_facing_sideways_leaves_sideways() {
        let a = ((0.0, 0.0), Dir::Right);
        let b = ((100.0, 0.0), Dir::Left);
        let straight = through(a, b, &[]);
        assert_eq!(straight, vec![(0.0, 0.0), (100.0, 0.0)]);
        let r = through(a, b, &[(50.0, 30.0)]);
        orthogonal(&r);
        assert!(r.contains(&(50.0, 30.0)), "{r:?}");
        assert_eq!((r[1].0 > 0.0, r[1].1), (true, 0.0), "{r:?}");
    }
}
