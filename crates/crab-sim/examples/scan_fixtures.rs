//! Generate isolated scan modules without opening a device or changing a project.
//!
//! cargo run --locked -p crab-sim --example scan_fixtures -- <empty-output-dir>
//!
//! The sheet generator refuses sheets with no blocks. The empty baseline is
//! a synthetic ABI module with no imports and an empty step.

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use crab_codegen::Program;
use crab_core::{Block, Library, Link, Logic, PortRef, Project};
use crab_kernel::engine::{Engine, Instance, Limits};
use crab_kernel::host::ModuleHost;
use crab_kernel::wasmi::Wasmi;
use crab_kernel::Kernel;
use crab_sim::mcu::{Manifest, StubIo};

// Execute both inputs to the toolchain with the PC engine. This checks behavior,
// including the import wrappers of the AOT input, not native execution speed.
fn verify(bytes: &[u8], manifest: &str, outputs: usize) -> Result<(), Box<dyn Error>> {
    let manifest = Manifest::parse(manifest)?;
    assert!(manifest.allow.is_empty());
    let module = Wasmi::new().load(
        bytes,
        &[],
        Limits::default(),
        ModuleHost::new(StubIo::default(), outputs),
    )?;
    assert_eq!(module.period_ms(), 1);
    let mut kernel = Kernel::new();
    let h = kernel.add(module, &[], 0)?;
    let mut rises = 0;
    let mut high = false;
    for ms in 1..=2100 {
        kernel.get_mut(h).unwrap().host_mut().now_ms = ms;
        kernel.step(h, 1)?;
        let m = kernel.get_mut(h).unwrap();
        if outputs > 0 {
            let next = m.host().outputs[0].as_int() == 1;
            rises += u32::from(next && !high);
            let (events, lost) = m.host_mut().take_events();
            assert_eq!(lost, 0);
            assert_eq!(
                events.iter().filter(|e| e.slot == 0).count(),
                usize::from(next != high)
            );
            assert_eq!(m.host().rises[0], rises);
            if outputs == 2 {
                assert_eq!(m.host().outputs[1].0, rises);
            }
            high = next;
        }
    }
    assert!(outputs == 0 || rises >= 2);
    Ok(())
}

fn block(id: &str, kind: &str) -> Block {
    Block {
        id: id.into(),
        kind: kind.into(),
        ..Block::default()
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let output = PathBuf::from(args.next().ok_or("expected an empty output directory")?);
    if args.next().is_some() {
        return Err("expected exactly one output directory".into());
    }
    if output.exists() && fs::read_dir(&output)?.next().is_some() {
        return Err("output directory must be empty".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (library, diagnostics) = Library::load(root.join("library"))?;
    if !diagnostics.is_empty() {
        return Err(format!("library diagnostics: {diagnostics:?}").into());
    }
    // Load only the configuration template; all logic and layout are replaced in memory.
    let mut project = Project::load(root.join("examples/blink"))?;
    project.config.board.fqbn = "esp32:esp32:esp32c6".into();
    project.config.run.period_ms = 1;
    project.layout = Default::default();
    fs::create_dir_all(&output)?;
    let empty = wat::parse_str(
        r#"(module
        (@custom "crab.mem" "\40\00\00\00")
        (memory (export "memory") 1 1)
        (func (export "abi_version") (result i32) i32.const 5)
        (func (export "step") (param i32))
        (func (export "init"))
        (func (export "period_ms") (result i32) i32.const 1)
        (func (export "outputs") (result i32) i32.const 0)
    )"#,
    )?;
    let manifest = "name = \"sheet1\"\nabi = 5\nperiod_ms = 1\nallow = []\n";
    verify(&empty, manifest, 0)?;
    for watch in [false, true] {
        let dir = output
            .join("empty")
            .join(if watch { "watch" } else { "plain" });
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("module.wasm"), &empty)?;
        fs::write(dir.join("module.wasm_aot"), &empty)?;
        fs::write(dir.join("module.toml"), manifest)?;
    }
    for fixture in ["gen", "gen_ctud"] {
        project.logic = Logic::default();
        project.logic.blocks.push(block("gen", "generator"));
        if fixture == "gen_ctud" {
            project.logic.blocks.push(block("ctud", "counter"));
            project.logic.links.push(Link {
                from: PortRef::new("gen", "out"),
                to: PortRef::new("ctud", "up"),
            });
        }
        let prepared = crab_codegen::prepare(&project, &library);
        for watch in [false, true] {
            let mut program = Program::build(&prepared, &library)?;
            program.auto_group_for_board(watch)?;
            let module = program.wasm_module_with(1, watch)?;
            let outputs = if watch { project.logic.blocks.len() } else { 0 };
            assert_eq!(module.watched.len(), outputs);
            verify(&module.wasm, &module.manifest, outputs)?;
            verify(&module.wasm_aot, &module.manifest, outputs)?;
            let dir = output
                .join(fixture)
                .join(if watch { "watch" } else { "plain" });
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("module.wasm"), &module.wasm)?;
            fs::write(dir.join("module.wasm_aot"), &module.wasm_aot)?;
            fs::write(dir.join("module.toml"), &module.manifest)?;
            println!(
                "{} ({} / {} bytes)",
                dir.display(),
                module.wasm.len(),
                module.wasm_aot.len()
            );
        }
    }
    // Cross the presence-mask boundary and the eight-block step cuts.
    project.logic = Logic::default();
    for i in 0..64 {
        let mut b = block(&format!("n{i}"), "constant");
        b.params
            .insert("value".into(), crab_core::ParamValue::Float(1.0));
        project.logic.blocks.push(b);
    }
    let mut program = Program::build(&project, &library)?;
    program.auto_group_for_board(true)?;
    let module = program.wasm_module_with(1, true)?;
    assert_eq!(module.tune_params.len(), 64);
    assert!(module
        .tune_params
        .iter()
        .zip(&module.watched)
        .all(|(p, label)| *label == format!("{}.out", p.block)));
    let manifest = Manifest::parse(&module.manifest)?;
    assert!(manifest.allow.is_empty());
    for bytes in [&module.wasm, &module.wasm_aot] {
        let mut m = crab_sim::mcu::McuModule::load(bytes, &manifest, 64)?;
        m.step(1)?;
        assert_eq!(m.outputs(), &[crab_kernel::Word::float(1.0); 64]);
    }
    let dir = output.join("tune64/watch");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("module.wasm"), &module.wasm)?;
    fs::write(dir.join("module.wasm_aot"), &module.wasm_aot)?;
    fs::write(dir.join("module.toml"), &module.manifest)?;
    // Independent dynamic outputs and an immediate consumer of n0. No
    // output of this sheet is a candidate for reuse across scans.
    project.logic = Logic::default();
    project.logic.blocks.push(block("gen", "generator"));
    for i in 0..63 {
        let id = format!("n{i}");
        project.logic.blocks.push(block(&id, "not"));
        project.logic.links.push(Link {
            from: PortRef::new(if i == 1 { "n0" } else { "gen" }, "out"),
            to: PortRef::new(&id, "in"),
        });
    }
    let mut program = Program::build(&project, &library)?;
    program.auto_group_for_board(true)?;
    let module = program.wasm_module_with(1, true)?;
    let manifest = Manifest::parse(&module.manifest)?;
    assert_eq!(module.watched.len(), 64);
    let slot = |label| module.watched.iter().position(|v| v == label).unwrap();
    for bytes in [&module.wasm, &module.wasm_aot] {
        let mut m = crab_sim::mcu::McuModule::load(bytes, &manifest, 64)?;
        for forced in [0, 1, 0] {
            assert!(m.force(slot("n0.out"), crab_kernel::Word::int(forced)));
            m.step(1)?;
            assert_eq!(m.outputs()[slot("n1.out")].as_int(), 1 - forced);
        }
        m.unforce(slot("n0.out"));
        for _ in 0..1100 {
            m.step(1)?;
            let level = m.outputs()[slot("gen.out")].as_int();
            for (i, label) in module.watched.iter().enumerate() {
                let v = if label == "gen.out" || label == "n1.out" {
                    level
                } else {
                    1 - level
                };
                assert_eq!(m.outputs()[i].as_int(), v);
            }
        }
    }
    let dir = output.join("dynamic64/watch");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("module.wasm"), &module.wasm)?;
    fs::write(dir.join("module.wasm_aot"), &module.wasm_aot)?;
    fs::write(dir.join("module.toml"), &module.manifest)?;
    println!(
        "dynamic64: gen={} n0={} n1={}",
        slot("gen.out"),
        slot("n0.out"),
        slot("n1.out")
    );
    println!("empty is a synthetic ABI module; watch and plain are identical.");
    Ok(())
}
