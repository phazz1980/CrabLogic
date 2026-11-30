//! Orthogonal routes of the wires between two ports (`specs/panel-editor`, task 4).

/// Grid the middle segment of a route lies on: half a module, 5 units.
const GRID: f32 = 5.0;

/// A route and the place of the number of the wire.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub points: Vec<(f32, f32)>,
    /// Y of the middle of the last vertical segment, where the number runs along the wire.
    pub label_y: f32,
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

/// Length of the short jog at a terminal when a vertical segment is moved sideways: 3.5 mm.
pub const JOG: f32 = 14.0;

/// Moves the vertical segments of the four-point route `[a, (ax, l), (bx, l), b]` sideways: the
/// wire leaves `a` (`down_a`: downwards, else upwards) with a short jog, runs up/down at `x_from`;
/// at the end the same towards `b` (`down_b`: leaves `b` downwards). Segments in the order
/// `a, jog, jog, vertical, level, level, vertical, jog, jog, b`, the moved ones only.
pub fn with_jogs(
    points: Vec<(f32, f32)>,
    (down_a, down_b): (bool, bool),
    jogs: crab_core::WireJogs,
) -> Vec<(f32, f32)> {
    let [a, p1, p2, b] = points[..] else {
        return points;
    };
    let level = p1.1;
    let sign = |down: bool| if down { 1.0 } else { -1.0 };
    // A jog stands JOG below (or above) its terminal, unless the user moved it up or down by hand.
    let ja = jogs.level_from.unwrap_or(a.1 + JOG * sign(down_a));
    let jb = jogs.level_to.unwrap_or(b.1 + JOG * sign(down_b));
    // A jog needs room between the terminal and the level.
    let fits = |j: f32, end: f32| (level - end).abs() > JOG * 1.5 && (level - j) * (j - end) >= 0.0;
    let mut out = vec![a];
    match jogs
        .from
        .filter(|&x| (x - a.0).abs() > 0.01 && fits(ja, a.1))
    {
        Some(x) => out.extend([(a.0, ja), (x, ja), (x, level)]),
        None => out.push(p1),
    }
    match jogs.to.filter(|&x| (x - b.0).abs() > 0.01 && fits(jb, b.1)) {
        Some(x) => out.extend([(x, level), (x, jb), (b.0, jb)]),
        None => out.push(p2),
    }
    out.push(b);
    out
}

/// The index of the first point of the middle (horizontal) segment of a route made by
/// [`with_jogs`]: after the jog at the start when there is one, else after the first vertical.
pub fn level_index(points: &[(f32, f32)]) -> usize {
    let jog_at_start = points.len() >= 6 && ((points[1].1 - points[0].1).abs() - JOG).abs() < 0.01;
    if jog_at_start {
        3
    } else {
        1
    }
}

/// The route of a wire that leaves `from` downwards and arrives at `to` from above.
///
/// When the two are on one vertical the wire is a straight line; otherwise it runs down from
/// `from`, across at the height `bend` (midway on the grid, moved by `stagger`, when `None`) and
/// down again to `to`.
#[cfg(test)]
pub fn drop(from: (f32, f32), to: (f32, f32), bend: Option<f32>, stagger: f32) -> Route {
    drop_with(from, to, bend, stagger, crab_core::WireJogs::default())
}

/// [`drop`] with the vertical segments the user moved sideways.
pub fn drop_with(
    from: (f32, f32),
    to: (f32, f32),
    bend: Option<f32>,
    stagger: f32,
    jogs: crab_core::WireJogs,
) -> Route {
    let moved = jogs.from.is_some_and(|x| (x - from.0).abs() > 0.01)
        || jogs.to.is_some_and(|x| (x - to.0).abs() > 0.01);
    if (from.0 - to.0).abs() < 0.01 && !moved {
        return Route {
            points: vec![from, to],
            label_y: (from.1 + to.1) / 2.0,
        };
    }
    let middle = bend.unwrap_or_else(|| ((from.1 + to.1) / 2.0 / GRID).round() * GRID + stagger);
    Route {
        points: with_jogs(
            vec![from, (from.0, middle), (to.0, middle), to],
            (true, false),
            jogs,
        ),
        label_y: (middle + to.1) / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_vertical_moved_sideways_leaves_its_terminal_with_a_jog() {
        let jogs = crab_core::WireJogs {
            from: Some(60.0),
            to: None,
            ..Default::default()
        };
        let r = drop_with((100.0, 10.0), (140.0, 93.0), Some(50.0), 0.0, jogs);
        assert_eq!(
            r.points,
            vec![
                (100.0, 10.0),
                (100.0, 10.0 + JOG),
                (60.0, 10.0 + JOG),
                (60.0, 50.0),
                (140.0, 50.0),
                (140.0, 93.0)
            ]
        );
        assert_eq!(level_index(&r.points), 3);
        // Both ends moved.
        let both = crab_core::WireJogs {
            from: Some(60.0),
            to: Some(180.0),
            ..Default::default()
        };
        let r = drop_with((100.0, 10.0), (140.0, 93.0), Some(50.0), 0.0, both);
        assert_eq!(r.points.len(), 8);
        assert_eq!(r.points[4], (180.0, 50.0));
        // No room for a jog: the route stays as it was.
        let r = drop_with((100.0, 10.0), (140.0, 30.0), Some(20.0), 0.0, jogs);
        assert_eq!(r.points.len(), 4);
        assert_eq!(level_index(&r.points), 1);
    }

    #[test]
    fn a_straight_wire_pulled_sideways_gets_a_vertical_of_its_own() {
        let jogs = crab_core::WireJogs {
            from: None,
            to: Some(130.0),
            ..Default::default()
        };
        let r = drop_with((100.0, 10.0), (100.0, 110.0), None, 0.0, jogs);
        assert!(r.points.len() > 2);
        assert!(r.points.iter().any(|p| (p.0 - 130.0).abs() < 0.01));
        assert_eq!(r.points.first(), Some(&(100.0, 10.0)));
        assert_eq!(r.points.last(), Some(&(100.0, 110.0)));
    }

    #[test]
    fn one_vertical_is_a_straight_line() {
        let r = drop((100.0, 10.0), (100.0, 90.0), Some(40.0), 0.0);
        assert_eq!(r.points, vec![(100.0, 10.0), (100.0, 90.0)]);
        assert_eq!(r.label_y, 50.0);
    }

    #[test]
    fn two_verticals_are_joined_across_midway_on_the_grid() {
        let r = drop((100.0, 10.0), (140.0, 93.0), None, 0.0);
        assert_eq!(
            r.points,
            vec![(100.0, 10.0), (100.0, 50.0), (140.0, 50.0), (140.0, 93.0)]
        );
        assert_eq!(r.label_y, 71.5);
    }

    #[test]
    fn the_bend_sets_the_height_of_the_crossing() {
        let r = drop((0.0, 0.0), (30.0, 100.0), Some(80.0), 0.0);
        assert_eq!(r.points[1], (0.0, 80.0));
        assert_eq!(r.points[2], (30.0, 80.0));
    }
}
