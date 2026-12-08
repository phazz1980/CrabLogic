//! A dropped block jumps to the nearest free place (specs/canvas-rules, task 7).

use crab_layout::{free_spot, BoxItem, Rect, World};

fn boxed(id: &str, x: i32, y: i32) -> BoxItem {
    BoxItem {
        id: id.into(),
        sheet: 1,
        rect: Rect { x, y, w: 60, h: 60 },
        ports: Vec::new(),
    }
}

fn world(mut blocks: Vec<BoxItem>) -> World {
    blocks.sort_by(|a, b| a.id.cmp(&b.id));
    World {
        blocks,
        nets: Vec::new(),
    }
}

#[test]
fn a_free_place_is_kept() {
    let w = world(vec![boxed("a", 0, 0), boxed("b", 200, 0)]);
    assert_eq!(free_spot(&w, "b", (200, 0)), (200, 0));
}

#[test]
fn a_block_too_close_moves_just_enough() {
    let w = world(vec![boxed("a", 0, 0), boxed("b", 70, 0)]);
    assert_eq!(free_spot(&w, "b", (70, 0)), (90, 0));
}

#[test]
fn the_wanted_place_snaps_to_the_grid() {
    let w = world(vec![boxed("b", 0, 0)]);
    assert_eq!(free_spot(&w, "b", (-36, -44)), (-40, -40));
}

#[test]
fn a_surrounded_place_finds_room_further_away() {
    let mut blocks = vec![boxed("me", 0, 0)];
    for (i, (x, y)) in [
        (-70, -70),
        (0, -70),
        (70, -70),
        (-70, 0),
        (70, 0),
        (-70, 70),
        (0, 70),
        (70, 70),
    ]
    .into_iter()
    .enumerate()
    {
        blocks.push(boxed(&format!("n{i}"), x, y));
    }
    let w = world(blocks);
    let (x, y) = free_spot(&w, "me", (0, 0));
    assert!(x.abs() >= 150 || y.abs() >= 150, "({x}, {y})");
    for b in w.blocks.iter().filter(|b| b.id != "me") {
        let gx = (b.rect.x - (x + 60)).max(x - (b.rect.x + 60));
        let gy = (b.rect.y - (y + 60)).max(y - (b.rect.y + 60));
        assert!(gx.max(gy) >= 20, "{} too close to ({x}, {y})", b.id);
    }
}

#[test]
fn blocks_of_other_sheets_do_not_count() {
    let mut a = boxed("a", 0, 0);
    a.sheet = 2;
    let w = world(vec![a, boxed("b", 10, 0)]);
    assert_eq!(free_spot(&w, "b", (10, 0)), (10, 0));
}
