//! Size of a block: a rule (ports, rows, caption length), not a measure of the screen, so the
//! check and every editor get the same box.

use crab_core::library::{BlockDef, PortDef};
use crab_core::vars::{VAR_GET, VAR_SET};
use crab_core::{Block, ParamValue};

use crate::GRID;

/// Height of the head of a box (its caption), px.
pub const HEAD_H: i32 = 20;
/// Height of one port row of a box, px.
pub const ROW_H: i32 = 20;
/// Height of a variable block (`get`, or `set` without an enable input), px.
pub const TAG_H: i32 = 20;
/// Narrowest box, px.
pub const MIN_BOX_W: i32 = 64;

/// Caption drawn on the block: the variable of `get`/`set`, the chosen symbol (`a > b`), the
/// library symbol (`&`, `TON`) or the block name.
pub fn block_title(block: &Block, def: Option<&BlockDef>) -> String {
    if widget_tag(block, def) {
        let is_screen = crab_core::project::is_screen_kind(&block.kind);
        let name = if is_screen {
            match block.params.get("caption") {
                Some(ParamValue::Text(t)) if !t.trim().is_empty() => t,
                _ => block.tag.as_ref().unwrap_or(&block.id),
            }
        } else {
            block.tag.as_ref().unwrap_or(&block.id)
        };
        let page = if is_screen { "Экран" } else { "Веб" };
        return format!("{page}:{name}");
    }
    if let Some(var) = block.var_name() {
        return var.to_owned();
    }
    def.map_or_else(
        || block.kind.clone(),
        |d| {
            chosen_symbol(block, d)
                .unwrap_or_else(|| d.info.symbol.clone().unwrap_or_else(|| d.info.name.clone()))
        },
    )
}

/// The caption of the chosen value of the parameter named by `symbol_param` (`a > b`).
fn chosen_symbol(block: &Block, def: &BlockDef) -> Option<String> {
    let param = def
        .params
        .iter()
        .find(|p| Some(&p.name) == def.info.symbol_param.as_ref())?;
    let value = block.params.get(&param.name).or(param.default.as_ref())?;
    param.choice_label(value).map(str::to_owned)
}

/// A widget card with one value: drawn like a variable, its caption inside.
pub fn widget_tag(block: &Block, def: Option<&BlockDef>) -> bool {
    crab_core::project::is_widget_kind(&block.kind)
        && def.is_some_and(|d| {
            d.active_inputs(&block.params).count() <= 1
                && d.active_outputs(&block.params).count() <= 1
        })
}

/// Width and height of the block, whole px; the width is a multiple of [`GRID`].
pub fn block_size(block: &Block, def: Option<&BlockDef>) -> (i32, i32) {
    let text = block_title(block, def);
    match block.kind.as_str() {
        VAR_GET | VAR_SET => {
            // Leave room for the inline icons. Only the extra en pin needs another row.
            let en = def.is_some_and(|d| d.inputs.len() > 1);
            let icons = if block.kind == VAR_SET { 28.0 } else { 16.0 };
            let padding = if en { 32.0 } else { 12.0 };
            let width = up_to_grid(text_w(&text, 12.0) + padding + icons);
            (width.max(50), if en { TAG_H * 2 } else { TAG_H })
        }
        _ if widget_tag(block, def) => (tag_width(&text), TAG_H),
        _ => {
            let (ins, outs): (Vec<&PortDef>, Vec<&PortDef>) = def.map_or_else(
                || (Vec::new(), Vec::new()),
                |d| {
                    (
                        d.active_inputs(&block.params).collect(),
                        d.active_outputs(&block.params).collect(),
                    )
                },
            );
            let rows = i32::try_from(ins.len().max(outs.len()).max(1)).unwrap_or(i32::MAX / 64);
            let longest = |ports: &[&PortDef]| {
                ports
                    .iter()
                    .map(|p| text_w(p.title(), 12.0))
                    .fold(0.0, f32::max)
            };
            let port_pad = if !ins.is_empty() && !outs.is_empty() {
                24.0
            } else {
                16.0
            };
            let ports_w = longest(&ins) + longest(&outs) + port_pad;
            let w = (text_w(&text, 11.0) + 10.0)
                .max(ports_w)
                .max(MIN_BOX_W as f32);
            (up_to_grid(w), HEAD_H + rows * ROW_H + 10)
        }
    }
}

fn tag_width(text: &str) -> i32 {
    up_to_grid(text_w(text, 11.0) + 10.0)
}

/// Rounds a width up to the grid.
#[allow(clippy::cast_possible_truncation)]
fn up_to_grid(w: f32) -> i32 {
    (w / GRID as f32).ceil() as i32 * GRID
}

/// Approximate text width: every character counts the same (Cyrillic as Latin).
#[allow(clippy::cast_precision_loss)]
fn text_w(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size * 0.58
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crab_core::{BlockPos, Library, Project};

    use super::*;

    #[test]
    fn block_width_fits_long_port_labels() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (lib, _) = Library::load(root.join("library")).unwrap();
        let mut project = Project::load(root.join("examples/pump")).unwrap();
        let id = project
            .add_block(&lib, "and", BlockPos::from_f32(1, 0.0, 0.0))
            .unwrap();
        let block = project.logic.block(&id).unwrap();
        let mut def = lib.get("and").unwrap().def.clone();
        def.inputs[0].label = Some("cancel".into());
        def.outputs[0].label = Some("blocked".into());
        let (w, _) = block_size(block, Some(&def));
        assert!(w >= 110, "expected wider box for cancel + blocked, got {w}");
    }
}
