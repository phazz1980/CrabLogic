//! The project as one canvas: every sheet is an area of one grid, so the geometry is checked
//! the same way on every sheet.

use std::collections::BTreeMap;

use crab_core::library::BlockDef;
use crab_core::vars::{VAR_GET, VAR_SET};
use crab_core::{Library, PortRef, Project};
use serde::{Deserialize, Serialize};

use crate::size::{block_size, HEAD_H, ROW_H};

/// Sheet `k` starts at `x = (k - 1) * SHEET_STRIDE` of the canvas.
pub const SHEET_STRIDE: i32 = 1_000_000;

/// A rectangle of the canvas, whole px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// A port on the edge of a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortPin {
    pub name: String,
    pub output: bool,
    pub at: (i32, i32),
}

/// A block placed on the canvas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoxItem {
    pub id: String,
    pub sheet: u32,
    pub rect: Rect,
    pub ports: Vec<PortPin>,
}

/// One input fed by a net, with its hand-set route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sink {
    pub port: PortRef,
    /// Where the middle segment runs (`WireRoute::bend`), canvas px.
    pub bend: Option<i32>,
    /// Drawn as two labelled stubs on purpose (`WireRoute::broken`).
    pub broken: bool,
}

/// An output and the inputs it feeds on the same sheet: one signal, drawn as one trunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Net {
    pub from: PortRef,
    pub sinks: Vec<Sink>,
}

/// Every placed block and every net of the project on one canvas, in id order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct World {
    pub blocks: Vec<BoxItem>,
    pub nets: Vec<Net>,
}

impl World {
    pub fn block(&self, id: &str) -> Option<&BoxItem> {
        self.blocks
            .binary_search_by(|b| b.id.as_str().cmp(id))
            .ok()
            .map(|i| &self.blocks[i])
    }

    /// Where a port lies on the canvas.
    pub fn port(&self, port: &PortRef, output: bool) -> Option<(i32, i32)> {
        self.block(&port.block)?
            .ports
            .iter()
            .find(|p| p.output == output && p.name == port.port)
            .map(|p| p.at)
    }
}

/// Project files carry any i32/f32, so everything is clamped once, here, to keep all downstream
/// sums inside i32: coordinates to ±`COORD_MAX` of their sheet, sheet numbers to `MAX_SHEETS`
/// (sheets past it share the last sheet's x). 2000 * 1e6 + 400k + sizes < i32::MAX.
const COORD_MAX: i32 = 400_000;
const MAX_SHEETS: u32 = 2000;

pub(crate) fn sheet_x(sheet: u32) -> i32 {
    // `MAX_SHEETS - 1` fits i32; the cast cannot truncate.
    (sheet.clamp(1, MAX_SHEETS) as i32 - 1) * SHEET_STRIDE
}

pub(crate) fn clamp_coord(v: i32) -> i32 {
    v.clamp(-COORD_MAX, COORD_MAX)
}

/// The canvas of the project: blocks with a place on a sheet (service blocks that live only in
/// the left panel are left out) and the links between blocks of the same sheet.
pub fn world(project: &Project, lib: &Library) -> World {
    let mut blocks = Vec::new();
    for block in &project.logic.blocks {
        let Some(pos) = project.layout.blocks.get(&block.id) else {
            continue;
        };
        // `resolve` adds parameter inputs, structure fields and variable types, as the views do.
        let def = lib.resolve(&project.logic, block).map(|l| &l.def);
        if def.is_some_and(|d| d.info.hidden && !d.info.pullable) {
            continue;
        }
        let (w, h) = block_size(block, def);
        let rect = Rect {
            x: sheet_x(pos.sheet) + clamp_coord(pos.x),
            y: clamp_coord(pos.y),
            w,
            h,
        };
        blocks.push(BoxItem {
            id: block.id.clone(),
            sheet: pos.sheet,
            rect,
            ports: ports(block, def, rect),
        });
    }
    blocks.sort_by(|a, b| a.id.cmp(&b.id));

    let mut nets: BTreeMap<PortRef, Vec<Sink>> = BTreeMap::new();
    let sheet_of = |id: &str| {
        blocks
            .binary_search_by(|b| b.id.as_str().cmp(id))
            .ok()
            .map(|i| blocks[i].sheet)
    };
    for link in &project.logic.links {
        let (Some(a), Some(b)) = (sheet_of(&link.from.block), sheet_of(&link.to.block)) else {
            continue;
        };
        if a != b {
            continue;
        }
        let route = project
            .layout
            .wires
            .get(&crab_core::Layout::wire_key(&link.to))
            .copied()
            .unwrap_or_default();
        // `as` saturates and maps NaN to 0.
        #[allow(clippy::cast_possible_truncation)]
        let bend = route
            .bend
            .map(|v| sheet_x(a) + clamp_coord(v.round() as i32));
        nets.entry(link.from.clone()).or_default().push(Sink {
            port: link.to.clone(),
            bend,
            broken: route.broken,
        });
    }
    let nets = nets
        .into_iter()
        .map(|(from, mut sinks)| {
            sinks.sort_by(|a, b| a.port.cmp(&b.port));
            Net { from, sinks }
        })
        .collect();
    World { blocks, nets }
}

/// Ports of a block on its edges: inputs left, outputs right, one per row of a box; a variable
/// block has its value in the middle (and `en` on the lower half).
fn ports(block: &crab_core::Block, def: Option<&BlockDef>, r: Rect) -> Vec<PortPin> {
    let Some(def) = def else {
        return Vec::new();
    };
    let tag = matches!(block.kind.as_str(), VAR_GET | VAR_SET)
        || crate::size::widget_tag(block, Some(def));
    let mut out = Vec::new();
    for (i, p) in def.active_inputs(&block.params).enumerate() {
        let i = i32::try_from(i).unwrap_or(0);
        let y = if !tag {
            r.y + HEAD_H + ROW_H * i + ROW_H / 2
        } else if r.h > ROW_H {
            r.y + r.h / 4 + r.h / 2 * i
        } else {
            r.y + r.h / 2
        };
        out.push(PortPin {
            name: p.name.clone(),
            output: false,
            at: (r.x, y),
        });
    }
    for (i, p) in def.active_outputs(&block.params).enumerate() {
        let i = i32::try_from(i).unwrap_or(0);
        let y = if !tag {
            r.y + HEAD_H + ROW_H * i + ROW_H / 2
        } else if r.h > ROW_H {
            r.y + r.h / 4
        } else {
            r.y + r.h / 2
        };
        out.push(PortPin {
            name: p.name.clone(),
            output: true,
            at: (r.x + r.w, y),
        });
    }
    out
}
