//! Code generation: a checked schema becomes a [`Program`], and every sheet of it a WASM module
//! (`wasm`) for the Rust master firmware.

pub mod block_check;
pub mod debug;
pub mod error;
pub mod estimate;
pub mod grouping;
pub mod retain;
pub mod rust_master;
pub mod sheet;
pub mod stats;
pub mod wasm;

use crab_core::{BlockDef, Library, Project};

pub use block_check::{check_block, BlockCheck, BlockDiag};
pub use error::GenError;
pub use program::{Input, Instance, Program, Signal, Source};
pub use rust_master::{
    block_has_cpp, check_project, has_cpp_code, rust_master_diagnostics, CPP_BLOCK_HINT,
};
pub use sheet::{GroupError, LocalVar, SheetError, SheetModule, Tag, TagKind, TagUse};
pub use wasm::display::DisplaySimPlan;
pub use wasm::{WasmError, WasmModule, MASTER_CAPS, MAX_BLOCK_CONFIG};

pub mod program;

/// Id of the sample instance of a block (the block editor and the canvas icons show it).
pub fn preview_id(def: &BlockDef) -> String {
    format!("{}_1", def.info.kind)
}

/// The project as the generators take it: disabled links dropped, and an unused output
/// (it waits in the project tree with nothing to write) left out. An unused input is
/// harmless and stays.
pub fn prepare(project: &Project, lib: &Library) -> Project {
    let mut project = project.without_disabled();
    // The project archive stores ordinary blocks in logic.toml and web blocks
    // in web.toml, then appends the latter when loading. Use that same stable
    // partition even for a project still in the editor, so saving it cannot
    // change generated module CRCs, debug slots or parameter indices.
    project
        .logic
        .blocks
        .sort_by_key(|block| crab_core::project::is_web_kind(&block.kind));
    apply_i2c_bus(&mut project, lib);
    for id in project.unused_tags(lib) {
        let output = project
            .logic
            .block(&id)
            .and_then(|b| lib.resolve(&project.logic, b))
            .is_some_and(|l| l.def.outputs.is_empty());
        // A virtual sensor still advertises its descriptor before placement on a sheet.
        let virtual_sensor = !project.config.zigbee_device.is_empty()
            && project
                .logic
                .block(&id)
                .is_some_and(|b| b.kind == "zigbee_sensor_probe");
        if output && !virtual_sensor {
            project.remove_block(&id).expect("listed by unused_tags");
        }
    }
    project
}

/// Puts the pins of the shared I2C bus into the blocks and expanders on it: the project's bus
/// `[i2c]`, else the board's default bus. Without either, the pins stay as they are.
fn apply_i2c_bus(project: &mut Project, lib: &Library) {
    let bus = if project.config.i2c.is_set() {
        Some((project.config.i2c.sda, project.config.i2c.scl))
    } else {
        crab_core::pins::BoardLayout::of_board(&project.config.board, lib.boards())
            .and_then(|layout| layout.default_bus())
    };
    let Some((sda, scl)) = bus else {
        return;
    };
    for e in &mut project.logic.expanders {
        (e.sda, e.scl) = (sda, scl);
    }
    for block in project
        .logic
        .blocks
        .iter_mut()
        .filter(|b| crab_core::project::I2C_BLOCKS.contains(&b.kind.as_str()))
    {
        block
            .params
            .insert("sda".into(), crab_core::ParamValue::Int(sda));
        block
            .params
            .insert("scl".into(), crab_core::ParamValue::Int(scl));
    }
}
