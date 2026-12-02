//! Where a block may stand: on the grid, `CLEAR_BLOCK` away from every block of its sheet.

use crab_core::{Library, Project};

use crate::world::{world, Rect, World, SHEET_STRIDE};
use crate::{CLEAR_BLOCK, GRID};

/// How far (in grid steps) the free place is looked for before the wanted one is kept.
const REACH: i32 = 500;

/// The grid point nearest to `want` where block `id` keeps clear of the other blocks of its
/// sheet; ties go to the smaller y, then the smaller x. Canvas px, like [`World`].
pub fn free_spot(world: &World, id: &str, want: (i32, i32)) -> (i32, i32) {
    let snap = |v: i32| (v + GRID / 2).div_euclid(GRID) * GRID;
    let want = (snap(want.0), snap(want.1));
    let Some(me) = world.block(id) else {
        return want;
    };
    let others: Vec<Rect> = world
        .blocks
        .iter()
        .filter(|b| b.sheet == me.sheet && b.id != id)
        .map(|b| b.rect)
        .collect();
    let fits = |x: i32, y: i32| {
        others.iter().all(|o| {
            let gx = (o.x - (x + me.rect.w)).max(x - (o.x + o.w));
            let gy = (o.y - (y + me.rect.h)).max(y - (o.y + o.h));
            gx.max(gy) >= CLEAR_BLOCK
        })
    };
    // Rings of growing size around the wanted point; a ring at r steps holds points no nearer
    // than r steps, so the search ends once r passes the best distance found.
    let mut best: Option<(i64, i32, i32)> = None;
    for r in 0..=REACH {
        if best.is_some_and(|(d, _, _)| i64::from(r * GRID).pow(2) > d) {
            break;
        }
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let (x, y) = (want.0 + dx * GRID, want.1 + dy * GRID);
                let d = i64::from(dx * GRID).pow(2) + i64::from(dy * GRID).pow(2);
                if best.is_some_and(|b| (d, y, x) >= b) || !fits(x, y) {
                    continue;
                }
                best = Some((d, y, x));
            }
        }
    }
    best.map_or(want, |(_, y, x)| (x, y))
}

/// Moves a placed block of the project to the nearest free place of its sheet.
pub fn place_free(project: &mut Project, lib: &Library, id: &str) {
    let Some(pos) = project.layout.blocks.get(id).copied() else {
        return;
    };
    let sheet_x = i32::try_from(pos.sheet.saturating_sub(1))
        .unwrap_or(0)
        .saturating_mul(SHEET_STRIDE);
    let (x, y) = free_spot(&world(project, lib), id, (sheet_x + pos.x, pos.y));
    if let Some(p) = project.layout.blocks.get_mut(id) {
        p.x = x - sheet_x;
        p.y = y;
    }
}

/// Gap between two rectangles along x and along y (negative when they overlap on that axis).
fn gaps(a: Rect, b: Rect) -> (i32, i32) {
    (
        (b.x - (a.x + a.w)).max(a.x - (b.x + b.w)),
        (b.y - (a.y + a.h)).max(a.y - (b.y + b.h)),
    )
}

/// Pushes blocks along one axis so that every pair of `pairs` keeps `CLEAR_BLOCK`; blocks keep
/// their order along that axis (`order`, fixed from the start so ties never swap) and move only
/// forward, onto the grid.
fn push(r: &mut [Rect], pairs: &[(usize, usize)], along_x: bool, order: &[usize]) {
    let pos = |q: &Rect| if along_x { (q.x, q.y) } else { (q.y, q.x) };
    let size = |q: &Rect| if along_x { q.w } else { q.h };
    let mut rank = vec![0; r.len()];
    for (k, &i) in order.iter().enumerate() {
        rank[i] = k;
    }
    let mut prev = i32::MIN;
    for &i in order {
        let mut lo = pos(&r[i]).0.max(prev);
        for &(a, b) in pairs {
            let other = if a == i {
                b
            } else if b == i {
                a
            } else {
                continue;
            };
            if rank[other] < rank[i] {
                lo = lo.max(pos(&r[other]).0 + size(&r[other]) + CLEAR_BLOCK);
            }
        }
        if lo > pos(&r[i]).0 {
            let lo = (lo + GRID - 1).div_euclid(GRID) * GRID;
            if along_x {
                r[i].x = lo;
            } else {
                r[i].y = lo;
            }
        }
        prev = pos(&r[i]).0;
    }
}

/// «Разложить без наложений»: the smallest pushes that give every two blocks of a sheet
/// `CLEAR_BLOCK`, keeping their order along x and along y. Returns the blocks that move, with
/// their new place (canvas px, like [`World`]).
pub fn untangle(world: &World) -> Vec<(String, (i32, i32))> {
    let mut sheets: Vec<u32> = world.blocks.iter().map(|b| b.sheet).collect();
    sheets.sort_unstable();
    sheets.dedup();
    let mut out = Vec::new();
    for sheet in sheets {
        let ids: Vec<&str> = world
            .blocks
            .iter()
            .filter(|b| b.sheet == sheet)
            .map(|b| b.id.as_str())
            .collect();
        let start: Vec<Rect> = world
            .blocks
            .iter()
            .filter(|b| b.sheet == sheet)
            .map(|b| b.rect)
            .collect();
        let mut r = start.clone();
        let sorted = |key: fn(&Rect) -> (i32, i32)| {
            let mut o: Vec<usize> = (0..r.len()).collect();
            o.sort_by_key(|&i| (key(&start[i]), i));
            o
        };
        let (by_x, by_y) = (sorted(|q| (q.x, q.y)), sorted(|q| (q.y, q.x)));
        let clashes = |r: &[Rect]| {
            let mut v = Vec::new();
            for i in 0..r.len() {
                for j in i + 1..r.len() {
                    let (gx, gy) = gaps(r[i], r[j]);
                    if gx.max(gy) < CLEAR_BLOCK {
                        v.push((i, j, gx >= gy));
                    }
                }
            }
            v
        };
        // Each clash is solved along the axis where the blocks are already further apart.
        for _ in 0..8 {
            let c = clashes(&r);
            if c.is_empty() {
                break;
            }
            let on = |x: bool| -> Vec<(usize, usize)> {
                c.iter().filter(|t| t.2 == x).map(|t| (t.0, t.1)).collect()
            };
            push(&mut r, &on(true), true, &by_x);
            push(&mut r, &on(false), false, &by_y);
        }
        if !clashes(&r).is_empty() {
            // Last resort that always ends: every two blocks sharing a band of y go apart in x.
            let mut band = Vec::new();
            for i in 0..r.len() {
                for j in i + 1..r.len() {
                    if gaps(r[i], r[j]).1 < CLEAR_BLOCK {
                        band.push((i, j));
                    }
                }
            }
            push(&mut r, &band, true, &by_x);
        }
        for (k, id) in ids.iter().enumerate() {
            if r[k] != start[k] {
                out.push(((*id).to_string(), (r[k].x, r[k].y)));
            }
        }
    }
    out
}

/// Applies [`untangle`] to one sheet of the project; returns how many blocks moved.
pub fn untangle_sheet(project: &mut Project, lib: &Library, sheet: u32) -> usize {
    let sheet_x = i32::try_from(sheet.saturating_sub(1))
        .unwrap_or(0)
        .saturating_mul(SHEET_STRIDE);
    let w = world(project, lib);
    let mut moved = 0;
    for (id, (x, y)) in untangle(&w) {
        if let Some(p) = project
            .layout
            .blocks
            .get_mut(&id)
            .filter(|p| p.sheet == sheet)
        {
            p.x = x - sheet_x;
            p.y = y;
            moved += 1;
        }
    }
    moved
}
