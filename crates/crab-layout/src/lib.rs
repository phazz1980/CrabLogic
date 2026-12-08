//! Geometry of the logic sheets (`specs/canvas-rules`): the one place that sizes blocks, lays
//! the sheets on one canvas, routes the wires and checks the clearances. The check, the editors
//! and the PDF all call it, so every one of them sees the same picture.

mod check;
mod place;
mod route;
mod size;
#[cfg(target_arch = "wasm32")]
mod wasm;
mod world;

pub use check::{
    check_geometry, violations, Branch, NetPath, Routes, Segment, Violation, ViolationKind,
};
pub use place::{free_spot, place_free, untangle, untangle_sheet};
pub use route::route;

pub use size::{block_size, block_title, widget_tag, HEAD_H, MIN_BOX_W, ROW_H, TAG_H};
pub use world::{world, BoxItem, Net, PortPin, Rect, Sink, World, SHEET_STRIDE};

/// Grid of the sheets, px.
pub const GRID: i32 = 10;
/// Least gap between two blocks, px.
pub const CLEAR_BLOCK: i32 = 20;
/// Least gap between a wire and a block it does not enter, px.
pub const CLEAR_WIRE: i32 = 10;
/// Least gap between parallel wires of different signals, px.
pub const CLEAR_LINES: i32 = 10;
