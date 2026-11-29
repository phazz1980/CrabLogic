//! The grid of an element (`specs/panel-elements`, task 10): the box is a rectangle of cells, the
//! terminals stand on its border, each in a cell of a side. The editor works on a flat list of pins
//! and turns it into the groups and cells of the element, and back.

use crate::panel_element::{ElementDef, Grid, GroupKind, Side, TerminalGroup};

/// The smallest box in cells.
pub const MIN_COLS: u16 = 3;
pub const MIN_ROWS: u16 = 2;
/// The largest box in cells.
pub const MAX_CELLS: u16 = 40;

/// A terminal on the border of the box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridPin {
    pub side: Side,
    /// The cell along the side: from the left on the top and bottom, from the top on the left and right.
    pub cell: u16,
    pub kind: GroupKind,
    pub name: String,
    /// The caption of the group that starts with this pin (empty: none, the group goes on).
    pub caption: String,
}

/// A terminal without a name is kept under a name of its own that starts with this mark (`~T0`):
/// wires can still be drawn to it, and the box draws no text by it.
pub const UNNAMED: char = '~';

/// Whether the terminal name `name` is the hidden one of a terminal without a name.
pub fn is_unnamed(name: &str) -> bool {
    name.starts_with(UNNAMED)
}

fn side_mark(side: Side) -> char {
    match side {
        Side::Top => 'T',
        Side::Bottom => 'B',
        Side::Left => 'L',
        Side::Right => 'R',
    }
}

/// The number of cells along `side` of a box of `cols` x `rows`.
pub fn side_len(side: Side, cols: u16, rows: u16) -> u16 {
    match side {
        Side::Top | Side::Bottom => cols,
        Side::Left | Side::Right => rows,
    }
}

const SIDES: [Side; 4] = [Side::Top, Side::Left, Side::Bottom, Side::Right];

/// The size of the box of `def` in cells; an element of the old layout gets the room its sides need.
pub fn size_of(def: &ElementDef) -> (u16, u16) {
    if !def.grid.is_empty() {
        return (def.grid.cols, def.grid.rows);
    }
    let mut used = [0u16; 4];
    for group in &def.groups {
        let i = SIDES.iter().position(|s| *s == group.side).unwrap_or(0);
        used[i] += group.terminals.len() as u16 + 1;
    }
    let along =
        |side: Side| used[SIDES.iter().position(|s| *s == side).unwrap_or(0)].saturating_sub(1);
    let cols = along(Side::Top).max(along(Side::Bottom)).max(MIN_COLS);
    let rows = along(Side::Left).max(along(Side::Right)).max(MIN_ROWS);
    (cols.min(MAX_CELLS), rows.min(MAX_CELLS))
}

/// The pins of `def`. An element of the old layout is laid out side by side with a free cell
/// between groups.
pub fn pins_of(def: &ElementDef) -> Vec<GridPin> {
    let placed = !def.grid.is_empty();
    let mut next = [0u16; 4];
    let mut pins = Vec::new();
    for (g, group) in def.groups.iter().enumerate() {
        let i = SIDES.iter().position(|s| *s == group.side).unwrap_or(0);
        for (n, name) in group.terminals.iter().enumerate() {
            let cell = if placed {
                def.grid.cells[g][n]
            } else {
                next[i] + n as u16
            };
            pins.push(GridPin {
                side: group.side,
                cell,
                kind: group.kind,
                // A terminal without a name shows as an empty one.
                name: if is_unnamed(name) {
                    String::new()
                } else {
                    name.clone()
                },
                caption: if n == 0 {
                    group.caption.clone()
                } else {
                    String::new()
                },
            });
        }
        next[i] += group.terminals.len() as u16 + 1;
    }
    pins
}

/// Writes the box of `cols` x `rows` and its `pins` into `def`: neighbours of one kind on one side
/// make a group, a pin with a caption starts a new one. Pins outside the box are left out.
pub fn apply(def: &mut ElementDef, cols: u16, rows: u16, pins: &[GridPin]) {
    let cols = cols.clamp(MIN_COLS, MAX_CELLS);
    let rows = rows.clamp(MIN_ROWS, MAX_CELLS);
    let mut groups: Vec<TerminalGroup> = Vec::new();
    let mut cells: Vec<Vec<u16>> = Vec::new();
    for side in SIDES {
        let mut mine: Vec<&GridPin> = pins
            .iter()
            .filter(|p| p.side == side && p.cell < side_len(side, cols, rows))
            .collect();
        mine.sort_by_key(|p| p.cell);
        let mut last: Option<&GridPin> = None;
        for pin in mine {
            let joins = last.is_some_and(|l| {
                l.kind == pin.kind && l.cell + 1 == pin.cell && pin.caption.is_empty()
            });
            if !joins {
                groups.push(TerminalGroup {
                    caption: pin.caption.clone(),
                    kind: pin.kind,
                    side,
                    terminals: Vec::new(),
                });
                cells.push(Vec::new());
            }
            if let (Some(group), Some(cell)) = (groups.last_mut(), cells.last_mut()) {
                // No name: a hidden one from the place, so that the terminal can still be wired.
                let name = if pin.name.is_empty() {
                    format!("{UNNAMED}{}{}", side_mark(side), pin.cell)
                } else {
                    pin.name.clone()
                };
                group.terminals.push(name);
                cell.push(pin.cell);
            }
            last = Some(pin);
        }
    }
    def.groups = groups;
    // The place of the drawing and the frame are not the pins' business: they stay.
    let (svg_at, frameless) = (def.grid.svg_at, def.grid.frameless);
    def.grid = Grid {
        cols,
        rows,
        cells,
        svg_at,
        frameless,
    };
}

/// Every place of the border a pin may be put in: the sides and cells nobody stands in.
pub fn free_cells(cols: u16, rows: u16, pins: &[GridPin]) -> Vec<(Side, u16)> {
    let mut free = Vec::new();
    for side in SIDES {
        for cell in 0..side_len(side, cols, rows) {
            if !pins.iter().any(|p| p.side == side && p.cell == cell) {
                free.push((side, cell));
            }
        }
    }
    free
}

/// The place of the border nearest to the point `(x, y)` given in cells from the top left corner of
/// the box, if it is within `reach` cells of the border.
pub fn nearest_place(cols: u16, rows: u16, (x, y): (f32, f32), reach: f32) -> Option<(Side, u16)> {
    let (w, h) = (f32::from(cols), f32::from(rows));
    let candidates = [
        (Side::Top, y.abs(), x, cols),
        (Side::Bottom, (y - h).abs(), x, cols),
        (Side::Left, x.abs(), y, rows),
        (Side::Right, (x - w).abs(), y, rows),
    ];
    candidates
        .into_iter()
        .filter(|(_, d, along, len)| {
            *d <= reach && *along >= -reach && *along <= f32::from(*len) + reach
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(side, _, along, len)| (side, (along.floor().max(0.0) as u16).min(len - 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(side: Side, cell: u16, kind: GroupKind, name: &str, caption: &str) -> GridPin {
        GridPin {
            side,
            cell,
            kind,
            name: name.into(),
            caption: caption.into(),
        }
    }

    fn element() -> ElementDef {
        ElementDef {
            id: "t".into(),
            name: "T".into(),
            prefix: "A".into(),
            ..Default::default()
        }
    }

    #[test]
    fn neighbours_of_one_kind_make_a_group_and_a_caption_splits_it() {
        let mut def = element();
        let pins = [
            pin(Side::Top, 0, GroupKind::Power, "L", "Питание"),
            pin(Side::Top, 1, GroupKind::Power, "N", ""),
            pin(Side::Top, 3, GroupKind::Plain, "1", ""),
            pin(Side::Left, 0, GroupKind::Plain, "2", ""),
            pin(Side::Left, 1, GroupKind::Plain, "3", "Датчики"),
        ];
        apply(&mut def, 6, 4, &pins);
        assert_eq!(def.groups.len(), 4);
        assert_eq!(def.groups[0].terminals, ["L", "N"]);
        assert_eq!(def.groups[0].caption, "Питание");
        assert_eq!(def.groups[1].terminals, ["1"]);
        assert_eq!(def.grid.cells[0], [0, 1]);
        assert_eq!(def.grid.cells[1], [3]);
        assert_eq!(def.validate(), Ok(()));
        // And back again.
        assert_eq!(pins_of(&def).len(), 5);
        assert_eq!(pins_of(&def)[2], pins[2]);
    }

    #[test]
    fn pins_outside_the_box_are_dropped_and_the_size_is_kept_in_bounds() {
        let mut def = element();
        let pins = [
            pin(Side::Top, 9, GroupKind::Plain, "1", ""),
            pin(Side::Top, 1, GroupKind::Plain, "2", ""),
        ];
        apply(&mut def, 1, 1, &pins);
        assert_eq!((def.grid.cols, def.grid.rows), (MIN_COLS, MIN_ROWS));
        assert_eq!(def.groups[0].terminals, ["2"]);
    }

    #[test]
    fn the_old_layout_is_laid_out_with_a_gap_between_groups() {
        let mut def = element();
        def.groups = vec![
            TerminalGroup::numbered("A", GroupKind::Power, Side::Top, 1, 2),
            TerminalGroup::numbered("B", GroupKind::Plain, Side::Top, 3, 2),
        ];
        let cells: Vec<u16> = pins_of(&def).iter().map(|p| p.cell).collect();
        assert_eq!(cells, [0, 1, 3, 4]);
        assert_eq!(size_of(&def), (5, MIN_ROWS));
    }

    #[test]
    fn free_places_leave_out_the_taken_ones() {
        let pins = [pin(Side::Top, 0, GroupKind::Plain, "1", "")];
        let free = free_cells(3, 2, &pins);
        assert_eq!(free.len(), 3 + 3 + 2 + 2 - 1);
        assert!(!free.contains(&(Side::Top, 0)));
        assert!(free.contains(&(Side::Bottom, 0)));
    }

    #[test]
    fn the_nearest_place_is_found_on_the_border_only() {
        assert_eq!(nearest_place(6, 4, (2.5, 0.2), 0.6), Some((Side::Top, 2)));
        assert_eq!(nearest_place(6, 4, (5.8, 1.5), 0.6), Some((Side::Right, 1)));
        assert_eq!(nearest_place(6, 4, (3.0, 2.0), 0.6), None);
        assert_eq!(
            nearest_place(6, 4, (2.5, 4.3), 0.6),
            Some((Side::Bottom, 2))
        );
    }

    #[test]
    fn a_grid_that_does_not_match_the_groups_is_refused() {
        let mut def = element();
        apply(
            &mut def,
            4,
            3,
            &[pin(Side::Top, 0, GroupKind::Plain, "1", "")],
        );
        def.grid.cells[0][0] = 9;
        assert!(def.validate().is_err());
    }
}
