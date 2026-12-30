//! Modules written by `crab-codegen` give the same numbers as the simulation of the schema.

use std::path::PathBuf;

use crab_codegen::Program;
use crab_core::{Library, ParamValue, Project, SignalType};
use crab_sim::mcu::{Manifest, McuModule, Word};
use crab_sim::schema::Simulation;

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn library() -> Library {
    let (lib, errors) = Library::load(repo_path("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    lib
}

/// The carrier value `expected` of the signal `label` as the 32-bit word the module must hold.
fn word(program: &Program, label: &str, expected: f64) -> Word {
    let name = label.replace('.', "_");
    let ty = program
        .signals
        .iter()
        .find(|s| s.name == name)
        .map_or(SignalType::Float, |s| s.ty);
    if ty == SignalType::Float {
        Word::float(expected as f32)
    } else {
        Word::int(expected as i32)
    }
}

/// Runs the sheet as a module next to the simulation and compares every output after every step.
fn compare(project_dir: &str, outputs: usize, steps: u32, dt: u32) {
    let lib = library();
    let project = Project::load(repo_path(project_dir)).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    let ports = built
        .watched
        .iter()
        .enumerate()
        .filter(|(_, label)| !label.starts_with("var:"))
        .collect::<Vec<_>>();
    assert_eq!(ports.len(), outputs, "{:?}", built.watched);
    for step in 0..steps {
        sim.step(dt).unwrap();
        module.step(dt).unwrap();
        for &(i, label) in &ports {
            let (block, port) = label.split_once('.').unwrap();
            let expected = word(&program, label, sim.output(block, port).unwrap());
            let got = module.outputs()[i];
            assert_eq!(got, expected, "step {step}: {label}");
        }
    }
}

#[test]
fn stateless_blocks_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_logic", 20, 40, 100);
}

#[test]
fn generator_single_cycle_and_bool_change_in_simulation_and_wasm() {
    let lib = library();
    let project = Project::from_sources(
        "pulse",
        "[project]\nname = \"pulse\"\n[board]\nfqbn = \"esp32:esp32:esp32\"\n",
        r#"
[[block]]
id = "gen"
type = "generator"
single_cycle = true
period = "30ms"
[[block]]
id = "enable"
type = "not"
const = { in = false }
[[link]]
from = "enable.out"
to = "gen.en"
[[block]]
id = "chg"
type = "bit_change"
[[link]]
from = "gen.out"
to = "chg.in"
"#,
        "",
    )
    .unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert_eq!(
        built
            .tune_params
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["period"]
    );
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    for (dt, pulse, changed) in [
        (10, 1, 0),
        (10, 0, 1),
        (10, 0, 0),
        (10, 1, 1),
        (10, 0, 1),
        (80, 1, 1),
        (30, 0, 1),
        (30, 1, 1),
    ] {
        sim.step(dt).unwrap();
        module.step(dt).unwrap();
        for (id, expected) in [("gen", pulse), ("chg", changed)] {
            let slot = built
                .watched
                .iter()
                .position(|s| *s == format!("{id}.out"))
                .unwrap();
            assert_eq!(module.outputs()[slot], Word::int(expected), "{id}");
            assert_eq!(sim.output(id, "out"), Some(f64::from(expected)), "{id}");
        }
    }
    let slot = |label| built.watched.iter().position(|s| s == label).unwrap();
    assert!(module.force(slot("enable.out"), Word::int(0)));
    module.step(10).unwrap();
    assert_eq!(module.outputs()[slot("gen.out")], Word::int(0));
    assert!(module.unforce(slot("enable.out")));
    module.set_params(&temporary_words(0, Some(Word::int(50))));
    for expected in [1, 0, 0, 0, 0, 1] {
        module.step(10).unwrap();
        assert_eq!(module.outputs()[slot("gen.out")], Word::int(expected));
    }
}

#[test]
fn timers_and_memory_blocks_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_timers", 10, 120, 50);
}

/// Set/unset the same isolated ABI words as the guarded firmware handler. Run the
/// actual generated WASM over multiple scans, not a mock of the block's logic.
fn temporary_words(slot: usize, value: Option<Word>) -> Vec<Word> {
    let present = 8 + slot * 2;
    let mut words = vec![Word::default(); present + 2];
    if let Some(value) = value {
        words[present] = Word::int(1);
        words[present + 1] = value;
    }
    words
}

// Drive the actual board entry in both forms of the generated code. Count
// imports independently of the host to detect accidental calls during sleep.
#[test]
fn sleeping_step_keeps_feedback_and_guards_each_debug_channel() {
    use wasmi::{Engine, Linker, Module, Store, Val};
    let lib = library();
    let p = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_strsel")).unwrap();
    let program = Program::build(&p, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let slot = |label| built.watched.iter().position(|s| s == label).unwrap() as i32;
    let (xr, nx, increment) = (slot("xr.out"), slot("nx.out"), slot("step.out"));
    #[derive(Default)]
    struct Trace {
        numeric: usize,
        text: usize,
        tune: usize,
        override_first: bool,
        xr: Option<f32>,
        nx: Option<f32>,
        force_increment: Option<f32>,
        increments: usize,
    }
    let engine = Engine::default();
    for image in [&built.wasm, &built.wasm_aot] {
        let module = Module::new(&engine, &image[..]).unwrap();
        let mut store = Store::new(&engine, Trace::default());
        let mut linker = Linker::<Trace>::new(&engine);
        for import in module.imports() {
            let name = import.name().to_owned();
            linker
                .func_new(
                    import.module(),
                    import.name(),
                    import.ty().func().unwrap().clone(),
                    move |mut ctx, args, result| {
                        let trace = ctx.data_mut();
                        match name.as_str() {
                            "output_i" | "output_f" => {
                                trace.numeric += 1;
                                if args[0].i32() == Some(xr) {
                                    trace.xr = args[1].f32().map(f32::from);
                                }
                                result[0] = args[1].clone();
                                if args[0].i32() == Some(increment) {
                                    trace.increments += 1;
                                    if let Some(v) = trace.force_increment {
                                        result[0] = Val::F32(v.into());
                                    }
                                }
                                if args[0].i32() == Some(nx) {
                                    trace.nx = args[1].f32().map(f32::from);
                                }
                            }
                            "tag_text" if args[0].i32() == Some(2) => {
                                trace.text += 1;
                                result[0] = Val::I32(0);
                            }
                            "tune_mask32" | "param_i" => {
                                trace.tune += 1;
                                result[0] = Val::I32(i32::from(
                                    name == "tune_mask32" && trace.override_first,
                                ));
                            }
                            "yield" => result[0] = Val::I32(10000),
                            _ => panic!("unexpected import: {name}"),
                        }
                        Ok(())
                    },
                )
                .unwrap();
        }
        let instance = linker.instantiate_and_start(&mut store, &module).unwrap();
        instance
            .get_typed_func::<(), ()>(&store, "init")
            .unwrap()
            .call(&mut store, ())
            .unwrap();
        let step = instance
            .get_typed_func::<(i32, i32), ()>(&store, "watch_step")
            .unwrap();
        for (n, flags) in [0, 0, 5, 2, 1, 0, 7].into_iter().enumerate() {
            *store.data_mut() = Trace::default();
            step.call(&mut store, (1, flags)).unwrap();
            let trace = store.data();
            assert_eq!(trace.numeric > 0, flags & 1 != 0);
            assert_eq!(trace.tune > 0, flags & 2 != 0);
            assert_eq!(trace.text > 0, flags & 4 != 0);
            assert_eq!(trace.xr, (flags & 1 != 0).then_some(n as f32 * 0.25));
        }
        // The increment has no inputs. Its consumer reads the effective
        // value in the same scan, while x, text and the feedback keep running.
        let mut x = 7.0 * 0.25;
        for (flags, force) in [
            (5, Some(1.5)),
            (13, Some(1.5)),
            (5, Some(-0.5)),
            (13, Some(-0.5)),
            (5, None),
            (13, None),
            (0, None),
            (8, None),
            (5, None),
        ] {
            *store.data_mut() = Trace {
                force_increment: force,
                ..Default::default()
            };
            step.call(&mut store, (1, flags)).unwrap();
            x += force.unwrap_or(0.25);
            let trace = store.data();
            assert_eq!(trace.increments, usize::from(flags == 5));
            assert_eq!(trace.nx, (flags & 1 != 0).then_some(x));
            assert_eq!(trace.text != 0, flags & 4 != 0);
        }
        *store.data_mut() = Trace {
            override_first: true,
            ..Default::default()
        };
        step.call(&mut store, (1, 2)).unwrap();
        assert!(store.data().tune >= 2);
        *store.data_mut() = Trace::default();
        step.call(&mut store, (1, 0)).unwrap();
        assert_eq!(
            store.data().tune,
            0,
            "reset clears the previous presence mask"
        );
        // The actual generated mask setter is applied without starting the
        // module again. Keep one numeric channel and one text slot.
        let mask = instance
            .get_typed_func::<(i32, i32), ()>(&store, "watch_mask32")
            .unwrap();
        for group in 0..5 {
            mask.call(&mut store, (group, 0)).unwrap();
        }
        mask.call(&mut store, (nx / 32, (1u32 << (nx % 32)) as i32))
            .unwrap();
        mask.call(&mut store, (4, 1)).unwrap();
        *store.data_mut() = Trace::default();
        step.call(&mut store, (1, 5)).unwrap();
        assert_eq!(store.data().numeric, 1);
        assert!(store.data().nx.is_some());
        assert_eq!(store.data().xr, None);
        assert_eq!(store.data().text, 1);
        let before = store.data().nx.unwrap();
        // This is the effective mask sent by the host for an unobserved
        // but forced predecessor. The downstream value must use the force.
        let effective = (1u32 << (nx % 32)) | (1u32 << (increment % 32));
        assert_eq!(nx / 32, increment / 32);
        mask.call(&mut store, (nx / 32, effective as i32)).unwrap();
        *store.data_mut() = Trace {
            force_increment: Some(1.5),
            ..Default::default()
        };
        step.call(&mut store, (1, 5)).unwrap();
        assert_eq!(store.data().increments, 1);
        assert_eq!(store.data().nx, Some(before + 1.5));
        assert_eq!(store.data().numeric, 2);
        // Release the predecessor and sample the downstream channel again.
        mask.call(&mut store, (nx / 32, (1u32 << (nx % 32)) as i32))
            .unwrap();
        *store.data_mut() = Trace::default();
        step.call(&mut store, (1, 5)).unwrap();
        assert_eq!(store.data().nx, Some(before + 1.75));
        assert_eq!(store.data().numeric, 1);
        for group in 0..5 {
            mask.call(&mut store, (group, 0)).unwrap();
        }
        *store.data_mut() = Trace::default();
        step.call(&mut store, (1, 5)).unwrap();
        assert_eq!((store.data().numeric, store.data().text), (0, 0));
        for group in 0..5 {
            mask.call(&mut store, (group, -1)).unwrap();
        }
        *store.data_mut() = Trace::default();
        step.call(&mut store, (1, 5)).unwrap();
        assert!(store.data().numeric > 1);
        assert!(store.data().text > 0);
    }
}

#[test]
fn forced_variable_is_used_by_both_read_and_write_in_one_step() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_logic")).unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let slot = |label| built.watched.iter().position(|s| s == label).unwrap();
    // xr reads x, nx adds one, xw writes the result back to x.
    for image in [&built.wasm, &built.wasm_aot] {
        let mut module = McuModule::load(image, &manifest, built.watched.len()).unwrap();
        assert!(module.force(slot("var:x"), Word::float(7.0)));
        module.step(1).unwrap();
        assert_eq!(module.outputs()[slot("xr.out")], Word::float(7.0));
        assert_eq!(module.outputs()[slot("nx.out")], Word::float(8.0));
        assert!(module.unforce(slot("var:x")));
        module.step(1).unwrap();
        assert_eq!(module.outputs()[slot("xr.out")], Word::float(7.0));
        assert_eq!(module.outputs()[slot("var:x")], Word::float(8.0));
    }
}

#[test]
fn grouped_steps_forward_watch_to_every_piece() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/blink")).unwrap();
    project.logic = Default::default();
    project.layout = Default::default();
    // More than 16 cuts of 8 blocks, including the final unwatched blocks.
    for i in 0..145 {
        let mut block = crab_core::Block {
            id: format!("c{i}"),
            kind: "constant".into(),
            ..Default::default()
        };
        block.params.insert("value".into(), ParamValue::Float(2.5));
        project.logic.blocks.push(block);
    }
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert_eq!(built.watched.len(), 128);
    let manifest = Manifest::parse(&built.manifest).unwrap();
    for image in [&built.wasm, &built.wasm_aot] {
        let mut m = McuModule::load(image, &manifest, 128).unwrap();
        m.step(1).unwrap();
        assert!(m.outputs().iter().all(|w| *w == Word::float(2.5)));
        use wasmi::{Engine, Linker, Module, Store, Val};
        let engine = Engine::default();
        let module = Module::new(&engine, &image[..]).unwrap();
        let mut store = Store::new(&engine, Vec::<i32>::new());
        let mut linker = Linker::<Vec<i32>>::new(&engine);
        for import in module.imports() {
            let name = import.name().to_owned();
            linker
                .func_new(
                    import.module(),
                    import.name(),
                    import.ty().func().unwrap().clone(),
                    move |mut ctx, args, results| {
                        match name.as_str() {
                            "output_f" => {
                                ctx.data_mut().push(args[0].i32().unwrap());
                                results[0] = args[1].clone();
                            }
                            "yield" => results[0] = Val::I32(10000),
                            "tune_mask32" | "param_i" => results[0] = Val::I32(0),
                            _ => panic!("unexpected {name}"),
                        }
                        Ok(())
                    },
                )
                .unwrap();
        }
        let instance = linker.instantiate_and_start(&mut store, &module).unwrap();
        let step = instance
            .get_typed_func::<(i32, i32), ()>(&store, "watch_step")
            .unwrap();
        let mask = instance
            .get_typed_func::<(i32, i32), ()>(&store, "watch_mask32")
            .unwrap();
        for group in 0..4 {
            mask.call(
                &mut store,
                (group, if group % 2 == 0 { 1 } else { i32::MIN }),
            )
            .unwrap();
        }
        step.call(&mut store, (1, 5)).unwrap();
        let mut observed = store.data().clone();
        observed.sort_unstable();
        assert_eq!(observed, [0, 63, 64, 127]);
        store.data_mut().clear();
        step.call(&mut store, (1, 13)).unwrap();
        assert!(store.data().is_empty(), "stable constants are still reused");
    }
}

#[test]
fn tune_groups_cross_split_steps_and_use_all_32_bits() {
    use crab_core::{Block, Logic};
    let tune_word_indexes = |slot: usize| (8 + 2 * slot, 9 + 2 * slot);

    let lib = library();
    let mut project = Project::load(repo_path("examples/blink")).unwrap();
    project.logic = Logic::default();
    project.layout = Default::default();
    for i in 0..64 {
        let mut b = Block {
            id: format!("n{i}"),
            kind: "constant".into(),
            ..Block::default()
        };
        b.params.insert("value".into(), ParamValue::Float(1.0));
        project.logic.blocks.push(b);
    }
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    assert_eq!(built.tune_params.len(), 64);
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let outputs: Vec<_> = built
        .tune_params
        .iter()
        .map(|p| {
            built
                .watched
                .iter()
                .position(|label| *label == format!("{}.out", p.block))
                .unwrap()
        })
        .collect();

    for image in [&built.wasm, &built.wasm_aot] {
        assert!(built.needs.iter().any(|cap| cap == "tune_mask32"));
        let mut module = McuModule::load(image, &manifest, outputs.len()).unwrap();
        for active in [&[0, 30, 31, 32, 61, 62, 63][..], &[1, 32, 63], &[]] {
            let mut words = vec![Word::default(); 136];
            for slot in active {
                let (presence, value) = tune_word_indexes(*slot);
                words[presence] = Word::int(1);
                words[value] = Word::float(-(*slot as f32));
            }
            module.set_params(&words);
            module.step(1).unwrap();
            for (slot, &output) in outputs.iter().enumerate() {
                let value = if active.contains(&slot) {
                    -(slot as f32)
                } else {
                    1.0
                };
                assert_eq!(module.outputs()[output], Word::float(value), "{slot}");
            }
        }
    }
}

#[test]
fn live_constant_changes_the_running_wasm_without_mutating_the_project() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_logic")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let slot = built
        .tune_params
        .iter()
        .position(|p| p.block == "one" && p.name == "value")
        .unwrap();
    let output = built
        .watched
        .iter()
        .position(|label| label == "one.out")
        .unwrap();
    wasmparser::Validator::new()
        .validate_all(&built.wasm_aot)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();

    module.step(10).unwrap();
    assert_eq!(module.outputs()[output], Word::float(1.0));
    module.set_params(&temporary_words(slot, Some(Word::float(0.0))));
    module.step(10).unwrap();
    assert_eq!(module.outputs()[output], Word::float(0.0));
    module.set_params(&temporary_words(slot, Some(Word::float(-2.5))));
    module.step(10).unwrap();
    assert_eq!(module.outputs()[output], Word::float(-2.5));
    module.set_params(&temporary_words(slot, None));
    module.step(10).unwrap();
    assert_eq!(module.outputs()[output], Word::float(1.0));
    assert_eq!(
        project
            .logic
            .blocks
            .iter()
            .find(|b| b.id == "one")
            .unwrap()
            .params["value"],
        ParamValue::Float(1.0)
    );
    assert!(program.wasm_module(1).unwrap().tune_params.is_empty());
    assert!(!built.needs.iter().any(|cap| cap == "tune1"));
}

#[test]
fn tuning_a_running_timer_preserves_elapsed_time_and_can_be_reset() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_timers")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let slot = built
        .tune_params
        .iter()
        .position(|p| p.block == "ton" && p.name == "time")
        .unwrap();
    let out = |label| built.watched.iter().position(|name| name == label).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    for _ in 0..10 {
        module.step(10).unwrap();
    }
    assert_eq!(module.outputs()[out("slow.out")], Word::int(1));
    assert_eq!(module.outputs()[out("ton.out")], Word::int(0));

    module.set_params(&temporary_words(slot, Some(Word::int(60))));
    module.step(10).unwrap();
    assert_eq!(module.outputs()[out("ton.out")], Word::int(1));
    module.set_params(&temporary_words(slot, None));
    module.step(10).unwrap();
    assert_eq!(module.outputs()[out("ton.out")], Word::int(0));
}

#[test]
fn pid_optional_outputs_follow_live_parameters() {
    let lib = library();
    let mut project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_ctrl")).unwrap();
    let build = |project: &Project| {
        Program::build(project, &lib)
            .unwrap()
            .wasm_module_with(1, true)
            .unwrap()
    };
    let before = build(&project);
    assert!(!before.watched.iter().any(|s| s == "pid.out_max_value"));
    for name in ["show_kp", "show_out_max"] {
        project
            .set_param(&lib, "pid", name, Some(ParamValue::Bool(true)))
            .unwrap();
    }
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    sim.step(10).unwrap();
    assert_eq!(sim.output("pid", "out_max_value"), Some(60.0));
    let built = build(&project);
    let slot = built
        .tune_params
        .iter()
        .position(|p| p.block == "pid" && p.name == "out_max")
        .unwrap();
    assert_eq!(
        built
            .tune_params
            .iter()
            .filter(|p| p.block == "pid")
            .count(),
        5
    );
    let out = |label| built.watched.iter().position(|name| name == label).unwrap();
    assert!(!built.watched.iter().any(|s| s == "pid.ki_value"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    assert_eq!(module.outputs()[out("pid.kp_value")], Word::float(2.0));
    assert_eq!(
        module.outputs()[out("pid.out_max_value")],
        Word::float(60.0)
    );
    module.set_params(&temporary_words(slot, Some(Word::float(35.0))));
    module.step(10).unwrap();
    assert_eq!(
        module.outputs()[out("pid.out_max_value")],
        Word::float(35.0)
    );
}

#[test]
fn structural_and_linked_parameters_are_ineligible() {
    let lib = library();
    let mut project =
        Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_logic")).unwrap();
    project.set_param_input(&lib, "one", "value", true).unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert!(!built.tune_params.iter().any(|p| p.block == "one"));
    assert!(built.tune_params.iter().any(|p| p.block == "three"));
    assert!(built.tune_params.iter().all(|p| p.name != "op"));
    assert!(built
        .tune_params
        .iter()
        .any(|p| p.block == "sc" && p.name == "clamp" && p.kind.name() == "bool"));
}

#[test]
fn live_integer_parameter_keeps_the_declared_bounds() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_bits")).unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    let bit = built
        .tune_params
        .iter()
        .find(|p| p.block == "rd" && p.name == "bit")
        .unwrap();
    assert_eq!(bit.kind.name(), "int");
    assert_eq!(bit.min, Some(0.0));
    assert_eq!(bit.max, Some(31.0));
}

#[test]
fn pins_match_the_simulation() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_hw")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(
        manifest.allow,
        ["gpio_read", "gpio_write", "adc_read", "pwm_write"]
    );
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    for step in 0..120u32 {
        // The button is pressed (pulled low) for a while; the level sweeps over the ADC range.
        let pressed = (30..70).contains(&step);
        let counts = (step * 53) % 4400;
        sim.bench_mut()
            .set_level(4, if pressed { 0.0 } else { 1.0 });
        sim.bench_mut().set_level(34, f64::from(counts));
        module.io_mut().gpio_in.insert(4, i32::from(!pressed));
        module.io_mut().adc_in.insert(34, counts as i32);
        sim.step(50).unwrap();
        module.step(50).unwrap();
        for (i, label) in built.watched.iter().enumerate() {
            let (block, port) = label.split_once('.').unwrap();
            let expected = word(&program, label, sim.output(block, port).unwrap());
            assert_eq!(module.outputs()[i], expected, "step {step}: {label}");
        }
        let io = module.io();
        for pin in [2_i64, 5] {
            let want = sim.bench().driven(pin).unwrap_or(0.0) as i32;
            assert_eq!(
                io.gpio_out.get(&(pin as i32)).copied().unwrap_or(0),
                want,
                "step {step}: pin {pin}"
            );
        }
        // Rounded half away from zero, in 32 bits like the module.
        let duty = sim.bench().driven(18).unwrap_or(0.0) as f32;
        let want = (duty * 2.55f32).round() as i32;
        assert_eq!(
            io.pwm_out.get(&18).copied().unwrap_or(0),
            want,
            "step {step}: pwm"
        );
    }
}

#[test]
fn on_fault_goes_to_the_master_with_the_pin() {
    let lib = library();
    let mut project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_hw")).unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    // Off by default: the inverted lamp goes high, the others low (no bits, any master runs them).
    let faults = |m: &McuModule| [2, 5, 18].map(|p| m.io().on_fault.get(&p).copied());
    assert_eq!(faults(&module), [Some(1), Some(0), Some(0)]);
    assert_eq!(built.needs, ["abi5", "on_fault"]);

    let set = |project: &mut Project, id: &str, v: i64| {
        let block = project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == id)
            .unwrap();
        block
            .params
            .insert("on_fault".into(), crab_core::ParamValue::Int(v));
    };
    set(&mut project, "lamp", 1);
    set(&mut project, "fan", 2);
    set(&mut project, "dim", 1);
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    assert_eq!(faults(&module), [Some(0), Some(2), Some(1)]);

    // Every output off by default and not inverted: the module needs no new master.
    set(&mut project, "lamp", 0);
    let lamp = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "lamp")
        .unwrap();
    lamp.params
        .insert("inverted".into(), crab_core::ParamValue::Bool(false));
    set(&mut project, "fan", 0);
    set(&mut project, "dim", 0);
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert_eq!(built.needs, ["abi5"], "no on_fault");
}

#[test]
fn blink_example_drives_the_led_like_the_simulation() {
    let lib = library();
    let project = Project::load(repo_path("examples/blink")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    assert!(built.manifest.contains("allow = [\"gpio_write\"]"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    let mut levels = std::collections::BTreeSet::new();
    for step in 0..60 {
        sim.step(50).unwrap();
        module.step(50).unwrap();
        let want = sim.bench().driven(2).unwrap_or(0.0) as i32;
        let got = module.io().gpio_out.get(&2).copied().unwrap_or(0);
        assert_eq!(got, want, "step {step}");
        levels.insert(got);
    }
    assert_eq!(levels.len(), 2, "the led must blink");
}

#[test]
fn numeric_edges_match_the_simulation() {
    // `n` starts 3 below i32::MAX and wraps; division by zero, remainders and mixed operands.
    compare("crates/crab-sim/tests/fixtures/wasm_edges", 13, 12, 100);
}

#[test]
fn float_rounding_and_remainder_edges_match_the_simulation() {
    // Rounding in `f32` (half away from zero, saturation, NaN) and `fmod` through `crab.math`.
    compare(
        "crates/crab-sim/tests/fixtures/wasm_float_edges",
        101,
        2,
        100,
    );
}

/// Levels of a DHT22 answer the master measures (`pulse_read`): released line, 80 µs low and high,
/// then 40 bits.
fn dht_levels(humidity_x10: u16, temp_x10: u16) -> Vec<u16> {
    let [h1, h0] = humidity_x10.to_be_bytes();
    let [t1, t0] = temp_x10.to_be_bytes();
    let sum = h1.wrapping_add(h0).wrapping_add(t1).wrapping_add(t0);
    let mut levels = vec![30, 80, 80];
    for byte in [h1, h0, t1, t0, sum] {
        for bit in (0..8).rev() {
            levels.push(50);
            levels.push(if byte >> bit & 1 != 0 { 70 } else { 27 });
        }
    }
    levels.push(50);
    levels
}

#[test]
fn sensors_are_drivers_on_the_master_buses() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_sensors")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["bus"]);
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let out = |module: &McuModule, label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        module.outputs()[i]
    };
    module.io_mut().pulse_in = dht_levels(555, 240);
    module.step(50).unwrap();
    assert_eq!(out(&module, "air.temp"), Word::float(24.0));
    assert_eq!(out(&module, "air.humidity"), Word::float(55.5));
    assert_eq!(out(&module, "air.ok"), Word::int(1));
    // No 1-Wire device answers on the PC: the DS18B20 drivers report a failed read.
    assert_eq!(out(&module, "t1.ok"), Word::int(0));
    assert_eq!(out(&module, "t2.ok"), Word::int(0));
}

#[test]
fn pcf8574_goes_through_the_master() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_pcf")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["pcf_read", "pcf_write"]);
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let out = |module: &McuModule, label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        module.outputs()[i]
    };
    // Keys are `address | sda << 8 | scl << 16`; fields: 0 the byte, 1 the chip answered.
    let inputs = 0x22 | 21 << 8 | 22 << 16;
    let relays = 0x24 | 21 << 8 | 22 << 16;
    // Optocouplers pull to ground: P1 low and the rest high means "second input pressed".
    module.io_mut().pcf_in.insert((inputs, 0), 0b1111_1101);
    module.io_mut().pcf_in.insert((inputs, 1), 1);
    module.step(50).unwrap();
    assert_eq!(out(&module, "inputs.p0"), Word::int(0));
    assert_eq!(out(&module, "inputs.p1"), Word::int(1));
    assert_eq!(out(&module, "inputs.ok"), Word::int(1));
    // Inverted relays: P3 on is a low bit, the rest stay high.
    assert_eq!(module.io().pcf_out[&relays], 0b1111_0111);
    module.io_mut().pcf_in.insert((inputs, 0), 0b1111_1110);
    module.step(50).unwrap();
    assert_eq!(module.io().pcf_out[&relays], 0b1111_1110);
}

#[test]
fn sensors_example_switches_pins_from_sensor_values() {
    let lib = library();
    let project = Project::load(repo_path("examples/sensors")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["gpio_write", "bus"]);
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    // 80 % at 20 °C from the DHT22; the DS18B20 does not answer on the PC.
    module.io_mut().pulse_in = dht_levels(800, 200);
    module.step(50).unwrap();
    let pin = |module: &McuModule, p: i32| module.io().gpio_out.get(&p).copied();
    assert_eq!(pin(&module, 26), Some(1), "humid: fan on");
    assert_eq!(pin(&module, 2), Some(1), "water sensor lost: fault lamp");
}

#[test]
fn uart_bytes_go_through_the_master() {
    let lib = library();
    let project = Project::load(repo_path("examples/uart_bytes")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["uart"]);
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module
        .io_mut()
        .uart_rx
        .entry(2)
        .or_default()
        .extend([65, 200]);
    module.step(10).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    // The port is opened once by each of its four blocks, with the speed and frame of the board.
    assert!(io.uart_cfg.contains(&(2, 1, 115200)));
    assert!(io.uart_cfg.contains(&(2, 2, 8)) && io.uart_cfg.contains(&(2, 5, 16)));
    assert_eq!(io.uart_cfg.iter().filter(|c| c.1 == 63).count(), 4);
    assert_eq!(
        io.uart_speed.get(&2),
        Some(&57600),
        "apply switches the speed"
    );
    // Echo: the bytes come back as one byte each; the scaled value goes out as a float.
    let tx = &io.uart_tx[&2];
    let bytes: Vec<_> = tx.iter().filter(|t| t.1 == 0).map(|t| t.0).collect();
    assert_eq!(bytes, [65, 200]);
    let floats: Vec<_> = tx
        .iter()
        .filter(|t| t.1 == 2)
        .map(|t| f32::from_bits(t.0 as u32))
        .collect();
    assert!(
        floats.len() >= 2 && (floats[0] - 25.49).abs() < 0.1,
        "{floats:?}"
    );
    let n = module.io().uart_cfg.len();
    module.step(10).unwrap();
    assert_eq!(module.io().uart_cfg.len(), n, "settings are sent once");
}

#[test]
fn zigbee_switch_preserves_blocks_but_omits_hardware_capability_when_off() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.config.board.fqbn = "esp32:esp32:esp32c6".into();
    project.config.board.model = None;
    for (kind, x) in [("zigbee_join", 100), ("zigbee_on_off", 260)] {
        let id = project
            .add_block(
                &lib,
                kind,
                crab_core::BlockPos {
                    sheet: 1,
                    x,
                    y: 100,
                },
            )
            .unwrap();
        if kind == "zigbee_join" {
            project.take_service_off_board(&id).unwrap();
        }
    }
    assert!(project.zigbee_enabled(), "legacy projects stay enabled");
    for flag in [None, Some(false), Some(true)] {
        project.config.run.zigbee_enabled = flag;
        project = Project::from_archive_bytes(&project.archive_bytes(&[]).unwrap(), "zigbee.crab")
            .unwrap();
        let enabled = flag.unwrap_or(true);
        assert_eq!(project.zigbee_enabled(), enabled);
        assert_eq!(project.config.board.fqbn, "esp32:esp32:esp32c6");
        let program = Program::build(&project, &lib).unwrap();
        let built = program.wasm_module(1).unwrap();
        assert_eq!(built.needs.iter().any(|s| s == "zigbee"), enabled);
        assert_eq!(
            project
                .logic
                .blocks
                .iter()
                .filter(|b| b.kind.starts_with("zigbee_"))
                .count(),
            2
        );
    }
}

#[test]
fn zigbee_on_off_respects_on_offline_setting() {
    let lib = library();
    let board = "[project]\nname = \"zigbee\"\n\n[board]\nfqbn = \"esp32:esp32:esp32c6\"\n";
    let build = |param: &str| {
        let logic = format!(
            r#"
[[block]]
id = "zb_net"
type = "zigbee_join"

[[block]]
id = "zb_sw"
type = "zigbee_on_off"
{param}

[[block]]
id = "di_set"
type = "digital_in"
pin = 3

[[block]]
id = "di_val"
type = "digital_in"
pin = 4

[[block]]
id = "led"
type = "digital_out"
pin = 2

[[link]]
from = "di_set.out"
to = "zb_sw.set"

[[link]]
from = "di_val.out"
to = "zb_sw.value"

[[link]]
from = "zb_sw.out"
to = "led.in"
"#
        );
        let project = Project::from_sources("zigbee", board, &logic, "").unwrap();
        let prepared = crab_codegen::prepare(&project, &lib);
        let program = Program::build(&prepared, &lib).unwrap();
        let built = program.wasm_module(1).unwrap();
        wasmparser::Validator::new()
            .validate_all(&built.wasm)
            .unwrap();
        wasmparser::Validator::new()
            .validate_all(&built.wasm_aot)
            .unwrap();
        let manifest = Manifest::parse(&built.manifest).unwrap();
        McuModule::load(&built.wasm, &manifest, 0).unwrap()
    };

    for param in ["", "on_offline = 0"] {
        let mut module = build(param);
        module.io_mut().zigbee_joined = false;
        module.io_mut().zigbee_value = true;
        module.step(20).unwrap();
        assert_eq!(module.io().gpio_out[&2], 0, "offline before join: {param}");

        module.io_mut().zigbee_joined = true;
        module.step(20).unwrap();
        assert_eq!(module.io().gpio_out[&2], 1, "joined: {param}");

        module.io_mut().zigbee_joined = false;
        module.step(20).unwrap();
        assert_eq!(module.io().gpio_out[&2], 0, "dropped back to off: {param}");
    }

    let mut hold = build("on_offline = 1");
    hold.io_mut().zigbee_joined = false;
    hold.io_mut().zigbee_value = true;
    hold.step(20).unwrap();
    assert_eq!(hold.io().gpio_out[&2], 0, "never joined yet starts false");

    // Local rising edge while online writes cluster value `true`.
    hold.io_mut().zigbee_joined = true;
    hold.io_mut().zigbee_value = false;
    hold.io_mut().gpio_in.insert(3, 1);
    hold.io_mut().gpio_in.insert(4, 1);
    hold.step(20).unwrap();
    assert!(hold.io().zigbee_value);
    assert_eq!(hold.io().gpio_out[&2], 1, "online reflects set value");

    // Network loss (including leave clearing cluster_value) holds the last online state.
    hold.io_mut().zigbee_joined = false;
    hold.io_mut().zigbee_value = false;
    hold.step(20).unwrap();
    assert_eq!(hold.io().gpio_out[&2], 1, "holds previous state offline");

    // Reconnecting syncs back to the live cluster state.
    hold.io_mut().zigbee_joined = true;
    hold.step(20).unwrap();
    assert_eq!(hold.io().gpio_out[&2], 0, "resumes live state on reconnect");
}

#[test]
fn uart_readers_on_two_ports_consume_separate_buffers() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/uart_bytes")).unwrap();
    let mut reader = project
        .logic
        .blocks
        .iter()
        .find(|b| b.kind == "uart_read")
        .unwrap()
        .clone();
    reader.id = "other_reader".into();
    reader
        .params
        .insert("port".into(), crab_core::ParamValue::Int(1));
    project.logic.blocks.push(reader);
    project.config.uart.push(crab_core::UartConfig::new(1));
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module
        .io_mut()
        .uart_rx
        .entry(1)
        .or_default()
        .extend([1, 2, 3]);
    module
        .io_mut()
        .uart_rx
        .entry(2)
        .or_default()
        .extend([65, 66]);
    module.step(10).unwrap();
    assert_eq!(module.io().uart_rx[&1].front(), Some(&2));
    assert_eq!(module.io().uart_rx[&2].front(), Some(&66));
    module.step(10).unwrap();
    assert_eq!(module.io().uart_rx[&1].front(), Some(&3));
    assert!(module.io().uart_rx[&2].is_empty());
    assert!(module.io().uart_tx[&2].contains(&(66, 0)));
}

#[test]
fn uart_lines_and_strings_work_in_a_module() {
    let lib = library();
    let project = Project::load(repo_path("examples/text_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|a| a == "text"), "{manifest:?}");
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let out = |module: &McuModule, label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        module.outputs()[i]
    };
    let rx = |module: &mut McuModule, text: &str| {
        module
            .io_mut()
            .uart_rx
            .entry(2)
            .or_default()
            .extend(text.bytes());
    };
    // One line per step, as in the C++ block; CR before LF is skipped.
    rx(&mut module, "25.55\r\nOn\n");
    module.step(10).unwrap();
    assert_eq!(module.io().uart_text[&2], b"T=25.5C\r\n");
    assert_eq!(out(&module, "len.out"), Word::int(5));
    module.step(10).unwrap();
    assert_eq!(module.io().uart_text[&2], b"T=25.5C\r\nT=25.5C\r\n");
    assert_eq!(out(&module, "is_on.out"), Word::int(1));
    assert_eq!(out(&module, "len.out"), Word::int(2));
    // A half line waits for its end.
    rx(&mut module, "7");
    module.step(10).unwrap();
    assert_eq!(out(&module, "len.out"), Word::int(2));
    rx(&mut module, "\n");
    module.step(10).unwrap();
    assert_eq!(out(&module, "len.out"), Word::int(1));
}

#[test]
fn text_blocks_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_text", 19, 3, 100);
}

/// The simulation does not limit text length, the module cuts it at its buffer (128 bytes).
#[test]
fn long_text_is_cut_at_the_buffer_end() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_textcut")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    assert_eq!(built.watched, ["len.out", "last.code"]);
    module.step(100).unwrap();
    // 4 copies of 26 bytes, then 24 of the fifth: the last byte is its last character `n`.
    assert_eq!(module.outputs()[0], Word::int(128));
    assert_eq!(module.outputs()[1], Word::int(i32::from(b'n')));
}

#[test]
fn wifi_and_ntp_work_in_a_module() {
    let lib = library();
    let project = Project::load(repo_path("examples/net_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|a| a == "net"), "{manifest:?}");
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let out = |module: &McuModule, label: &str| {
        let i = built
            .watched
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("{label}: {:?}", built.watched));
        module.outputs()[i]
    };
    module.step(10).unwrap();
    // Settings go out once, the radio request is the client every step.
    let io = module.io();
    assert_eq!(io.net_text[&1], "MyNetwork");
    assert_eq!(io.net_text[&2], "secret123");
    assert_eq!(io.net_text[&8], "pool.ntp.org");
    assert_eq!(io.net_num[&1], 1);
    assert_eq!(io.net_num[&2], 3_600_000);
    assert!(io.net_num.contains_key(&63) && io.net_num.contains_key(&64));
    assert_eq!(io.net_radio, 1);
    assert_eq!(out(&module, "clock.valid"), Word::int(0));
    assert_eq!(out(&module, "addr_len.out"), Word::int(0));
    assert_eq!(out(&module, "work.out"), Word::int(0));
    // Connected, time known: 2026-11-04 (Wednesday) 10:30:15 UTC, zone +3 -> 13:30:15.
    let unix = 1_793_788_215u32;
    let io = module.io_mut();
    io.net_wifi.insert(0, 1);
    io.net_wifi.insert(4, i32::from_le_bytes([192, 168, 1, 77]));
    io.net_unix = Some(unix);
    module.step(10).unwrap();
    assert_eq!(out(&module, "clock.valid"), Word::int(1));
    assert_eq!(out(&module, "clock.hour"), Word::int(13));
    assert_eq!(out(&module, "clock.minute"), Word::int(30));
    assert_eq!(out(&module, "clock.unix"), Word::int(unix as i32));
    assert_eq!(out(&module, "addr_len.out"), Word::int(12));
    assert_eq!(out(&module, "time_len.out"), Word::int(8));
    assert_eq!(out(&module, "work.out"), Word::int(1));
}

#[test]
fn lan8720_settings_go_to_the_master() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/eth_lan8720")).unwrap();
    // The example's tags are the old kinds: here they are the same tags of its slave block.
    for block in project.logic.blocks.iter_mut() {
        if matches!(block.kind.as_str(), "modbus_write" | "modbus_read") {
            block.kind = "modbus_tag".into();
            block
                .params
                .insert("device".into(), ParamValue::Text("slave".into()));
        }
    }
    let step = |project: &Project| {
        let program = Program::build(project, &lib).unwrap();
        let built = program.wasm_module_with(1, true).unwrap();
        let manifest = Manifest::parse(&built.manifest).unwrap();
        let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
        module.step(10).unwrap();
        module.io().eth_num.clone()
    };
    // The preset "ESP32 + LAN8720 module": PHY 1, MDC 23, MDIO 18, no power pin, clock in on GPIO0.
    let num = step(&project);
    let got: Vec<i32> = (7..=12).map(|c| num[&c]).collect();
    assert_eq!(got, [1, 1, 23, 18, -1, 0]);
    assert!(!num.contains_key(&2) && !num.contains_key(&5) && !num.contains_key(&6));
    assert_eq!(num[&1], 1);
    assert!(num.contains_key(&63));
    // Own pins.
    let eth = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "eth")
        .unwrap();
    for (k, v) in [
        ("preset", ParamValue::Text("custom".into())),
        ("mdc", ParamValue::Int(32)),
        ("power_pin", ParamValue::Int(33)),
        ("clock", ParamValue::Int(3)),
    ] {
        eth.params.insert(k.into(), v);
    }
    let num = step(&project);
    let got: Vec<i32> = (7..=12).map(|c| num[&c]).collect();
    assert_eq!(got, [1, 1, 32, 18, 33, 3]);
}

#[test]
fn ethernet_and_wifi_work_together_in_a_module() {
    let lib = library();
    let project = Project::load(repo_path("examples/net_eth_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|a| a == "net"), "{manifest:?}");
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let out = |module: &McuModule, label: &str| {
        let i = built
            .watched
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("{label}: {:?}", built.watched));
        module.outputs()[i]
    };
    module.step(10).unwrap();
    // The pins, the chip select and the MAC byte go to the master once; DHCP is on.
    let io = module.io();
    assert_eq!(io.eth_num[&2], 14);
    assert_eq!(io.eth_num[&3], 12);
    assert_eq!(io.eth_num[&4], 13);
    assert_eq!(io.eth_num[&5], 15);
    assert_eq!(io.eth_num[&6], 41);
    assert_eq!(io.eth_num[&1], 1);
    assert!(io.eth_num.contains_key(&63));
    assert!(!io.eth_text.contains_key(&1));
    // NTP asks for the Ethernet interface; Wi-Fi settings are independent.
    assert_eq!(io.net_num[&3], 1);
    assert_eq!(io.net_text[&1], "MyNetwork");
    assert_eq!(out(&module, "work.out"), Word::int(0));
    assert_eq!(out(&module, "eth_len.out"), Word::int(0));
    // Both up, time known.
    let io = module.io_mut();
    io.eth_state.insert(0, 1);
    io.eth_state.insert(1, i32::from_le_bytes([10, 0, 0, 5]));
    io.net_wifi.insert(0, 1);
    io.net_wifi.insert(4, i32::from_le_bytes([192, 168, 1, 77]));
    io.net_unix = Some(1_793_788_215);
    module.step(10).unwrap();
    assert_eq!(out(&module, "eth_len.out"), Word::int(8));
    assert_eq!(out(&module, "wifi_len.out"), Word::int(12));
    assert_eq!(out(&module, "work.out"), Word::int(1));
}

#[test]
fn mqtt_goes_through_the_master() {
    let lib = library();
    let project = Project::load(repo_path("examples/mqtt_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|a| a == "net"), "{manifest:?}");
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    // Settings go out once, the filter is registered in the first slot.
    let io = module.io();
    assert_eq!(io.mqtt_text[&1], "broker.hivemq.com");
    assert_eq!(io.mqtt_num[&1], 1883);
    assert_eq!(io.mqtt_num[&4], 2);
    assert!(io.mqtt_num.contains_key(&63));
    assert_eq!(io.mqtt_filters, ["crab/led"]);
    // No link, nothing published.
    assert!(io.mqtt_published.is_empty());
    // A message arrives and the module echoes it back once the client is connected.
    let io = module.io_mut();
    io.mqtt_state.insert(0, 1);
    io.mqtt_receive("crab/led", "1");
    module.step(10).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    assert_eq!(
        io.mqtt_published,
        [("crab/echo".to_string(), "1".to_string(), false)]
    );
}

#[test]
fn mqtt_off_keeps_wires_but_sends_no_mqtt_or_sparkplug_operations() {
    let lib = library();
    for fixture in [
        "examples/mqtt_wasm",
        "examples/sparkplug_c6_ncmd",
        "examples/sparkplug_c6_text",
    ] {
        let mut p = Project::load(repo_path(fixture)).unwrap();
        let original = p.logic.clone();
        p.config.run.mqtt_enabled = Some(false);
        let prepared = crab_codegen::prepare(&p, &lib);
        assert_eq!(prepared.logic.links, original.links);
        let built = Program::build(&prepared, &lib)
            .unwrap()
            .wasm_module_with(1, true)
            .unwrap();
        assert!(!built.needs.iter().any(|n| n.starts_with("sparkplug")));
        let manifest = Manifest::parse(&built.manifest).unwrap();
        let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
        module.io_mut().mqtt_state.insert(0, 1);
        for _ in 0..3 {
            module.step(10).unwrap();
        }
        let io = module.io();
        assert!(io.mqtt_num.is_empty() && io.mqtt_text.is_empty());
        assert!(io.mqtt_published.is_empty() && io.mqtt_filters.is_empty());
        assert!(io.sp_metrics.is_empty() && io.sp_cmd_specs.is_empty() && !io.sp_complete);
        for (i, label) in built.watched.iter().enumerate() {
            if label.ends_with(".connected")
                || label.ends_with(".valid")
                || label.ends_with(".received")
            {
                assert_eq!(module.outputs()[i], Word::int(0), "{fixture}: {label}");
            }
        }
    }
}

#[test]
fn web_page_goes_through_the_master() {
    let lib = library();
    let project = Project::load(repo_path("examples/web_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|a| a == "net"), "{manifest:?}");
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    // The setup comes once, before any widget works: layout, table, interface, password.
    assert!(io.web_complete);
    // Wi-Fi (bit 1) and the «Система» page (bit 4).
    assert_eq!(io.web_mask, 5);
    assert_eq!(io.web_pass, "1234");
    assert!(
        io.web_layout.starts_with("{\"t\":\"Модуль\""),
        "{}",
        io.web_layout
    );
    assert!(io.web_layout.contains("\"k\":\"slider\""));
    assert!(io.web_layout.contains("\"k\":\"textin\""));
    assert!(io.web_layout.contains("\"y\":1"));
    assert!(io.web_layout.contains("\"k\":\"chart\""));
    assert!(io.web_layout.contains("\"k\":\"select\""));
    // An image of a widget (`tank_2`) is not a widget of its own. The shape and the image (layer -1)
    // go first, under the rest: the other widgets follow them.
    let kinds: Vec<u8> = io.web_items.iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        [0, 0, 0, 0, 2, 0, 0, 4, 1, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0]
    );
    // The network form: defaults from the block, one widget of the table; the saved ssid is shown.
    assert_eq!(io.web_net.len(), 10);
    assert_eq!(io.web_net[0], "home");
    assert_eq!(io.web_net[2], "1");
    // The slider keeps its initial value; the text input its initial text.
    assert_eq!(io.web_items[3].value, 25.0);
    assert_eq!(io.web_items[4].text, "CRAB");
    // The chart: 30 points and a period of 2 s go to the master, which samples the value itself.
    assert_eq!(io.web_items[7].points, 30);
    assert_eq!(io.web_items[7].value, 25.0);
    module.step(10).unwrap();
    let io = module.io();
    assert_eq!(io.web_items[5].value, 25.0, "value shown from the slider");
    assert_eq!(io.web_items[8].text, "Привет, CRAB");
    assert_eq!(io.web_items[17].text, "home", "ssid from the form");
    // The page changes the switch, the slider and the name.
    let io = module.io_mut();
    io.web_items[2].value = 1.0;
    io.web_items[3].value = 70.0;
    io.web_items[4].text = "Мир".to_string();
    module.step(10).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    assert_eq!(io.web_items[5].value, 70.0);
    assert_eq!(io.web_items[6].value, 1.0, "led follows the switch");
    assert_eq!(io.web_items[8].text, "Привет, Мир");
}

#[test]
fn integer_web_chart_sends_its_active_input_to_master() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/web_wasm")).unwrap();
    project
        .logic
        .links
        .retain(|l| !(l.to.block == "trend" && l.to.port == "in"));
    let chart = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "trend")
        .unwrap();
    chart
        .params
        .insert("integer".into(), crab_core::ParamValue::Bool(true));
    chart
        .consts
        .insert("in_i".into(), crab_core::ParamValue::Int(37));
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    assert_eq!(io.web_items[7].kind, 4);
    assert_eq!(io.web_items[7].value, 37.0);
}

#[test]
fn multi_series_web_chart_registers_each_typed_slot_and_requires_new_renderer() {
    use crab_core::{BlockPos, PortRef};
    let lib = library();
    let mut project = Project::load(repo_path("examples/web_wasm")).unwrap();
    project
        .logic
        .links
        .retain(|l| !(l.to.block == "trend" && l.to.port == "in"));
    let primary = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "trend")
        .unwrap();
    primary.consts.insert("in".into(), ParamValue::Float(12.5));
    let mut names = vec!["trend".to_owned()];
    for (n, signal, port, value) in [
        (2, 2, "in_i", ParamValue::Int(37)),
        (3, 3, "in_b", ParamValue::Bool(true)),
        (4, 1, "in", ParamValue::Float(8.25)),
    ] {
        let id = project
            .add_block(
                &lib,
                "web_chart",
                BlockPos {
                    sheet: 1,
                    x: 100 * n,
                    y: 100,
                },
            )
            .unwrap();
        project
            .set_param(&lib, &id, "signal", Some(ParamValue::Int(signal)))
            .unwrap();
        project
            .set_param(
                &lib,
                &id,
                "series_owner",
                Some(ParamValue::Text("trend".into())),
            )
            .unwrap();
        project
            .set_param(&lib, &id, "series_index", Some(ParamValue::Int(n as i64)))
            .unwrap();
        project
            .set_input_const(&lib, &PortRef::new(&id, port), Some(value))
            .unwrap();
        names.push(id);
    }
    let mut bindings = serde_json::Map::new();
    for (index, name) in names.iter().enumerate() {
        bindings.insert(
            if index == 0 {
                "value".into()
            } else {
                format!("value{}", index + 1)
            },
            serde_json::json!(name),
        );
    }
    project.dashboard = Some(serde_json::json!({"version":1,"widgets":[{"id":"trend","type":"trend","bind":bindings}],"tags":[{"name":"trend","type":"number"}]}).to_string());
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert!(built.needs.iter().any(|need| need == "web_chart_series"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    let layout: serde_json::Value = serde_json::from_str(&io.web_layout).unwrap();
    assert_eq!(layout["widgets"].as_array().unwrap().len(), 1);
    assert_eq!(layout["widgets"][0]["bind"].as_object().unwrap().len(), 4);
    let tags = layout["tags"].as_array().unwrap();
    let mut distinct = std::collections::HashSet::new();
    for (i, (name, value)) in names.iter().zip([12.5, 37.0, 1.0, 8.25]).enumerate() {
        let tag = tags.iter().find(|t| t["name"] == name.as_str()).unwrap();
        let idx = tag["i"].as_u64().unwrap() as usize;
        assert!(distinct.insert(idx));
        assert_eq!(io.web_items[idx].kind, 4);
        assert_eq!(io.web_items[idx].value, value);
        if i == 2 {
            assert_eq!(tag["type"], "bool");
        }
        if i == 1 {
            assert_eq!(tag["cType"], "int");
        }
    }
}

#[test]
fn chart_definition_does_not_overwrite_its_connected_copy() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/web_wasm")).unwrap();
    project
        .logic
        .links
        .retain(|l| !(l.to.block == "trend" && l.to.port == "in"));
    let copy = project
        .add_tag_copy(
            "trend",
            crab_core::BlockPos {
                sheet: 1,
                x: 100,
                y: 100,
            },
        )
        .unwrap();
    project
        .set_input_const(
            &lib,
            &crab_core::PortRef::new(&copy, "in"),
            Some(crab_core::ParamValue::Float(42.0)),
        )
        .unwrap();
    project.logic.order.push(crab_core::OrderLink {
        before: copy,
        after: "trend".into(),
    });
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    assert_eq!(
        module
            .io()
            .web_items
            .iter()
            .find(|item| item.kind == 4)
            .unwrap()
            .value,
        42.0,
        "unused owner runs after copy, but must not write zero"
    );
}

/// A linked input holds a control: the number input shows the slider and the page cannot change it.
#[test]
fn a_linked_input_holds_a_web_control() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/web_wasm")).unwrap();
    project.logic.links.push(crab_core::Link {
        from: "level.out".parse().unwrap(),
        to: "inp.in".parse().unwrap(),
    });
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    // The table follows the layout: the item of the input is the one captioned «Уставка».
    let at = |layout: &str, caption: &str| {
        let pos = layout.find(&format!("\"l\":\"{caption}\"")).unwrap();
        layout[..pos].matches("\"k\":").count() - 1
    };
    let io = module.io();
    let (slider, input) = (at(&io.web_layout, "Уровень"), at(&io.web_layout, "Уставка"));
    assert_eq!(io.web_items[input].value, io.web_items[slider].value);
    let io = module.io_mut();
    io.web_items[slider].value = 70.0;
    io.web_items[input].value = 5.0;
    module.step(10).unwrap();
    assert_eq!(
        module.io().web_items[input].value,
        70.0,
        "the schema wins over the page"
    );
}

#[test]
fn type_conversions_match_the_simulation() {
    // 40 steps of -0.5 pass the ties (-0.5, -1.5, ...) and whole values in every mode.
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_convert")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let ports = built
        .watched
        .iter()
        .filter(|label| !label.starts_with("var:"))
        .count();
    assert!(ports >= 5, "{:?}", built.watched);
    compare(
        "crates/crab-sim/tests/fixtures/wasm_convert",
        ports,
        40,
        100,
    );
}

#[test]
fn parameters_read_from_inputs_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_param_in", 10, 80, 50);
}

#[test]
fn generators_match_the_simulation_on_every_scan_step() {
    for dt in [10, 50, 100, 250, 1500] {
        compare("crates/crab-sim/tests/fixtures/wasm_generator", 7, 300, dt);
    }
}

/// A generator that stays enabled follows `(t % period) < on` whatever the scan step is,
/// also when a scan skips several phases (`specs/generator-deadline`).
#[test]
fn generator_keeps_the_phase_of_the_time_when_scans_skip_phases() {
    let lib = library();
    let project =
        Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_generator")).unwrap();
    let pairs = [
        ("g1", 100u32, 100u32),
        ("g2", 300, 500),
        ("g4", 13, 7),
        ("g7", 2, 1),
        ("g5", 1, 1),
    ];
    for dt in [10u32, 50, 250, 1500, 777] {
        let mut sim = Simulation::new(&project.logic, &lib).unwrap();
        let mut t = 0u32;
        for _ in 0..400 {
            sim.step(dt).unwrap();
            t += dt;
            for (id, on, off) in pairs {
                let want = (t % (on + off)) < on;
                let got = sim.output(id, "out").unwrap() != 0.0;
                assert_eq!(got, want, "{id} dt={dt} t={t}");
            }
        }
    }
}

#[test]
fn abs_sq_sqrt_match_the_simulation() {
    // Outputs: xr, nx, d, di and the six blocks under test.
    compare("crates/crab-sim/tests/fixtures/wasm_math", 12, 40, 100);
}

#[test]
fn bit_and_word_blocks_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_bits", 32, 60, 100);
}

#[test]
fn number_change_scale_table_and_random_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_misc", 7, 80, 100);
}

#[test]
fn string_change_matches_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_strchg", 4, 40, 100);
}

#[test]
fn pid_and_selectors_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_ctrl", 36, 100, 100);
}

#[test]
fn trigonometry_and_pow_go_through_the_master() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_trig")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    assert!(built.manifest.contains("\"math\""), "{}", built.manifest);
    compare("crates/crab-sim/tests/fixtures/wasm_trig", 11, 50, 100);
}

#[test]
fn flash_store_matches_the_simulation() {
    // Outputs: xr, step, nx, gen, keep, cr, nc.
    compare("crates/crab-sim/tests/fixtures/wasm_retain", 7, 60, 100);
}

#[test]
fn retained_variables_are_loaded_and_saved_through_the_master() {
    use crab_sim::mcu::StubIo;
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_retain")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    assert!(built.manifest.contains("\"retain\""), "{}", built.manifest);
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let count_at = |module: &McuModule| {
        let i = built.watched.iter().position(|l| l == "nc.out").unwrap();
        module.outputs()[i]
    };
    let mut first = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    for _ in 0..30 {
        first.step(100).unwrap();
    }
    assert_eq!(count_at(&first), Word::int(30));
    // The counter changes every scan, so it never rests: nothing is written until a whole
    // period (10 minutes) has passed.
    assert_eq!(first.io().retain.len(), 1, "{:?}", first.io().retain);
    first.step(600_000).unwrap();
    assert_eq!(count_at(&first), Word::int(31));
    // Then the counter is written; the flash_store key holds its float.
    let kept = first.io().retain.clone();
    assert_eq!(kept.len(), 2, "{kept:?}");
    let saved = kept
        .values()
        .copied()
        .filter(|v| (1..=31).contains(v))
        .count();
    assert_eq!(saved, 1, "{kept:?}");
    // After a restart the counter goes on from what flash holds.
    let io = StubIo {
        retain: kept.clone(),
        ..Default::default()
    };
    let mut second = McuModule::load_with(&built.wasm, &manifest, built.watched.len(), io).unwrap();
    second.step(100).unwrap();
    let last = kept
        .values()
        .copied()
        .filter(|v| (1..=31).contains(v))
        .max()
        .unwrap();
    assert_eq!(count_at(&second), Word::int(last + 1));
}

#[test]
fn text_selectors_and_variables_match_the_simulation() {
    compare("crates/crab-sim/tests/fixtures/wasm_strsel", 10, 40, 100);
}

/// FNV-1a as the key of a retained variable (`crab-codegen` hashes `name:type`).
fn retain_key(name: &str, ty: &str) -> i32 {
    let mut hash: u32 = 0x811c_9dc5;
    for b in format!("{name}:{ty}").bytes() {
        hash = (hash ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    hash as i32
}

#[test]
fn feedback_reads_flash_before_first_scan() {
    let lib = library();
    let mut p = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_retain")).unwrap();
    p.logic = toml::from_str(
        r#"
[[var]]
name = "x"
type = "bool"
retain = true
init = true
[[block]]
id = "edge"
type = "bit_change"
[[block]]
id = "write"
type = "var_set"
var = "x"
write_enable = true
const = { in = false }
[[block]]
id = "read"
type = "var_get"
var = "x"
[[link]]
from = "read.out"
to = "edge.in"
[[link]]
from = "edge.out"
to = "write.en"
"#,
    )
    .unwrap();
    let mut sim = Simulation::new(&p.logic, &lib).unwrap();
    for _ in 0..2 {
        assert_eq!(sim.output("read", "out"), Some(1.0));
        for _ in 0..5 {
            sim.step(10).unwrap();
            assert_eq!(sim.var("x"), Some(1.0));
        }
        sim.reset().unwrap();
    }
    p.logic.vars[0].init = Some(ParamValue::Bool(false));
    let built = Program::build(&p, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let slot = |label| built.watched.iter().position(|s| s == label).unwrap();
    for value in [0, 1] {
        let mut io = crab_sim::mcu::StubIo::default();
        io.retain.insert(retain_key("x", "bool"), value);
        let mut m = McuModule::load_with(&built.wasm, &manifest, built.watched.len(), io).unwrap();
        for _ in 0..10 {
            m.step(10).unwrap();
            assert_eq!(m.outputs()[slot("edge.out")], Word::int(0));
            assert_eq!(m.outputs()[slot("read.out")], Word::int(value));
        }
    }
}

#[test]
fn variable_writer_remembers_its_input_across_other_writes() {
    let lib = library();
    for (kind, value, original, other) in [
        ("bool", "false", Word::int(0), Word::int(1)),
        ("int", "42", Word::int(42), Word::int(7)),
        ("float", "1.5", Word::float(1.5), Word::float(7.0)),
        ("string", "\"abc\"", Word::int(0), Word::int(0)),
    ] {
        let logic = format!(
            r#"
[[var]]
name = "x"
type = "{kind}"
[[block]]
id = "writer"
type = "var_set"
var = "x"
write_on_change = true
write_enable = true
const = {{ in = {value} }}
[[block]]
id = "reader"
type = "var_get"
var = "x"
"#
        );
        let project = Project::from_sources("write", "[project]\nname = \"write\"\n[board]\nfqbn = \"esp32:esp32:esp32\"\n", &logic, "[[sheet]]\nnumber = 2\nname = \"read\"\n[block.reader]\nx = 40.0\ny = 40.0\nsheet = 2\n").unwrap();
        let built = Program::build(&project, &lib)
            .unwrap()
            .wasm_module_with(1, true)
            .unwrap();
        let manifest = Manifest::parse(&built.manifest).unwrap();
        let mut m = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
        let mut sim = Simulation::new(&project.logic, &lib).unwrap();
        m.step(10).unwrap();
        sim.step(10).unwrap();
        if kind == "string" {
            let (&id, first) = m.text_tags().iter().next().unwrap();
            assert_eq!(first, b"abc");
            assert_eq!(sim.var_text("x"), Some("abc"));
            m.set_text_tag(id, b"other".to_vec());
            sim.set_var_text("x", "other");
            m.step(10).unwrap();
            sim.step(10).unwrap();
            assert_eq!(m.text_tags()[&id], b"other");
            assert_eq!(sim.var_text("x"), Some("other"));
        } else {
            let id = (0..16).find(|&id| m.tag(id).is_some()).unwrap();
            assert_eq!(m.tag(id), Some(original), "{kind}");
            m.set_tag(id, other);
            let external = if kind == "bool" { 1.0 } else { 7.0 };
            sim.set_var("x", external);
            m.step(10).unwrap();
            sim.step(10).unwrap();
            assert_eq!(m.tag(id), Some(other), "{kind}");
            assert_eq!(sim.var("x"), Some(external), "{kind}");
        }
    }
}

#[test]
fn texts_cross_sheets_and_are_kept_in_flash() {
    use crab_sim::mcu::StubIo;
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_xsheet")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let first = program.wasm_module_with(1, true).unwrap();
    let second = program.wasm_module_with(2, true).unwrap();
    for built in [&first, &second] {
        assert!(
            built.manifest.contains("\"tag_text\""),
            "{}",
            built.manifest
        );
    }
    assert!(
        second.manifest.contains("\"retain_text\""),
        "{}",
        second.manifest
    );
    let load = |built: &crab_codegen::WasmModule, io: StubIo| {
        let manifest = Manifest::parse(&built.manifest).unwrap();
        McuModule::load_with(&built.wasm, &manifest, built.watched.len(), io).unwrap()
    };
    let frozen = retain_key("frozen", "String");
    let mut io = StubIo::default();
    io.retain_text.insert(frozen, b"preset".to_vec());
    let mut m1 = load(&first, StubIo::default());
    let mut m2 = load(&second, io);
    // Numbers and texts that cross the border go from one module to the other after every scan.
    let relay = |from: &McuModule, to: &mut McuModule| {
        for id in 0..16 {
            if let Some(w) = from.tag(id) {
                to.set_tag(id, w);
            }
        }
        for (id, text) in from.text_tags() {
            to.set_text_tag(*id, text.clone());
        }
    };
    let out = |built: &crab_codegen::WasmModule, m: &McuModule, label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        m.outputs()[i]
    };
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    for step in 0..40u32 {
        sim.step(100).unwrap();
        m1.step(100).unwrap();
        relay(&m1, &mut m2);
        m2.step(100).unwrap();
        for (built, m) in [(&first, &m1), (&second, &m2)] {
            for (i, label) in built.watched.iter().enumerate() {
                // The simulation has no flash: the kept text only shows in the module.
                if label == "frl.out" || label.starts_with("var:") {
                    continue;
                }
                let (block, port) = label.split_once('.').unwrap();
                let expected = word(&program, label, sim.output(block, port).unwrap());
                assert_eq!(m.outputs()[i], expected, "step {step}: {label}");
            }
        }
    }
    // The text that crossed was the number printed on the first sheet.
    assert_ne!(out(&second, &m2, "mgl.out"), Word::int(0));
    assert_eq!(out(&second, &m2, "hl.out"), Word::int(5));
    // The kept text is read at start (`frozen`), the written one goes to flash.
    assert_eq!(out(&second, &m2, "frl.out"), Word::int(6));
    // The text changes every scan: it is written once a whole period has passed.
    m2.step(600_000).unwrap();
    let saved = m2
        .io()
        .retain_text
        .get(&retain_key("name", "String"))
        .cloned();
    assert!(
        saved.is_some_and(|t| t.starts_with(b"n=")),
        "{:?}",
        m2.io().retain_text
    );
}

#[test]
fn blocks_on_expander_pins_match_the_simulation() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_expander")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["pcf_read", "pcf_write"]);
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    let key_in = 34 | 0xFF << 8 | 0xFF << 16;
    let key_out = 32 | 0xFF << 8 | 0xFF << 16 | 1 << 24;
    for step in 0..60u32 {
        // Buttons to the ground (pressed = low), the limit switch on the output chip too.
        let level = |period: u32| i32::from((step / period).is_multiple_of(2));
        let (p2, p3, p15) = (level(3), level(5), level(7));
        for (pin, v) in [(2, p2), (3, p3), (15, p15)] {
            sim.bench_mut().set_level(pin, f64::from(v));
        }
        let io = module.io_mut();
        io.pcf_in.insert(
            (key_in, 0),
            0xFF & !(1 << 2) & !(1 << 3) | p2 << 2 | p3 << 3,
        );
        io.pcf_in.insert((key_in, 1), 1);
        io.pcf_in
            .insert((key_out, 0), 0xFFFF & !(1 << 15) | p15 << 15);
        io.pcf_in.insert((key_out, 1), 1);
        sim.step(50).unwrap();
        module.step(50).unwrap();
        for (i, label) in built.watched.iter().enumerate() {
            let (block, port) = label.split_once('.').unwrap();
            let expected = word(&program, label, sim.output(block, port).unwrap());
            assert_eq!(module.outputs()[i], expected, "step {step}: {label}");
        }
        // The chip gets the physical levels of the outputs, inputs high.
        let mut want: i32 = 0xFFFF;
        for pin in [4, 5, 9] {
            let v = sim.bench().driven(pin).unwrap_or(0.0) as i32;
            want = want & !(1 << pin) | v << pin;
        }
        assert_eq!(module.io().pcf_out[&key_out], want, "step {step}: relays");
    }
}

#[test]
fn sparkplug_node_and_metrics_reach_the_master_ops() {
    let lib = library();
    let project =
        Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_sparkplug")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|a| a == "net"), "{manifest:?}");
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    assert_eq!(io.sp_text[&1], "Plant");
    assert_eq!(io.sp_text[&2], "Esp1");
    assert!(io.sp_complete, "setup is announced once");
    assert_eq!(io.sp_enable, 1, "an unconnected en means enabled");
    assert!(
        built.needs.iter().any(|n| n == "sparkplug_text"),
        "capability gate"
    );
    let text_slot = io.sp_metrics.iter().position(|m| m.0 == "Mode").unwrap();
    assert_eq!(io.sp_metric_text[&text_slot], "Авто");
    let mut metrics = io.sp_metrics.clone();
    metrics.sort();
    assert_eq!(
        metrics,
        [
            ("Hot".to_string(), 0, 1),
            ("Mode".to_string(), 3, 0),
            ("Temperature".to_string(), 2, 21.5f32.to_bits()),
            ("Whole".to_string(), 1, 22), // float_to_int rounds 21.5
        ]
    );
}

#[test]
fn network_settings_follow_text_variables() {
    use crab_sim::mcu::StubIo;
    let lib = library();
    let project = Project::load(repo_path("examples/wifi_bound")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let key = retain_key("Сеть", "String");
    let run = |kept: Option<&[u8]>| {
        let mut io = StubIo::default();
        if let Some(text) = kept {
            io.retain_text.insert(key, text.to_vec());
        }
        let mut module =
            McuModule::load_with(&built.wasm, &manifest, built.watched.len(), io).unwrap();
        module.step(10).unwrap();
        module.step(10).unwrap();
        (module.io().net_text.get(&1).cloned(), module.io().net_radio)
    };
    // The name from the variable (the initial one, or the one kept in flash) goes to the master.
    assert_eq!(run(None), (Some("MyNetwork".to_owned()), 1));
    assert_eq!(run(Some(b"HomeNet")), (Some("HomeNet".to_owned()), 1));
    // Without a name the client stays off.
    assert_eq!(run(Some(b"")), (Some(String::new()), 0));
}

#[test]
fn uart_frame_format_comes_from_an_input() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_uartfmt")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let io = module.io();
    assert_eq!(io.uart_format.get(&2).map(String::as_str), Some("8E1"));
    assert_eq!(io.uart_speed.get(&2), Some(&19200));
}

#[test]
fn uart_control_uses_project_port_and_validates_commands() {
    use crab_core::{ParamValue, UartConfig};
    let lib = library();
    let mut project =
        Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_uartfmt")).unwrap();
    let control = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "cfg")
        .unwrap();
    control.kind = "uart_control".into();
    control.params.clear();
    control.params.insert("port".into(), ParamValue::Int(2));
    project.config.uart.push(UartConfig::new(2));

    let run = |format: &str, apply: bool, rate: i64| {
        let mut project = project.clone();
        let control = project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == "cfg")
            .unwrap();
        control
            .consts
            .insert("apply".into(), ParamValue::Bool(apply));
        control
            .consts
            .insert("new_speed".into(), ParamValue::Int(rate));
        let src = project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == "fmt")
            .unwrap();
        src.params
            .insert("value".into(), ParamValue::Text(format.into()));
        let program = Program::build(&project, &lib).unwrap();
        let built = program.wasm_module_with(1, true).unwrap();
        let manifest = Manifest::parse(&built.manifest).unwrap();
        let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
        module.step(10).unwrap();
        let io = module.io();
        let first = (io.uart_speed[&2], io.uart_format.get(&2).cloned());
        // Simulate a separate observed hardware change. A held input must not reapply.
        module.io_mut().uart_speed.insert(2, 38_400);
        module.step(10).unwrap();
        assert_eq!(module.io().uart_speed[&2], 38_400);
        first
    };
    assert_eq!(run("8E1", true, 19200), (19200, Some("8E1".into())));
    assert_eq!(run("8E1", false, 19200), (9600, None));
    assert_eq!(run("invalid", true, 19200), (9600, None));
    assert_eq!(run("8E1", true, 200), (9600, None));
    assert_eq!(run("", true, 19200), (19200, None));
    assert_eq!(run("8E1", true, 0), (9600, Some("8E1".into())));

    let mut conflict = project.clone();
    let mut duplicate = conflict.logic.block("cfg").unwrap().clone();
    duplicate.id = "other".into();
    conflict.logic.blocks.push(duplicate);
    assert!(Program::build(&conflict, &lib).is_err());
    project.config.uart.clear();
    assert!(Program::build(&project, &lib).is_err());
}

#[test]
fn uart_read_on_usb_takes_the_console_input() {
    let lib = library();
    let project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_uartin")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    // The master must have the input (`tin`) to run this module.
    assert!(
        built.needs.contains(&"uart_input".to_owned()),
        "{:?}",
        built.needs
    );
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let len = built.watched.iter().position(|l| l == "len.out").unwrap();
    // The console of the master is port 0: no settings go to it, the line comes whole.
    module.io_mut().uart_rx.entry(0).or_default().extend(
        b"hello
",
    );
    module.step(10).unwrap();
    assert_eq!(module.outputs()[len], Word::int(5));
    assert!(
        module.io().uart_cfg.is_empty(),
        "{:?}",
        module.io().uart_cfg
    );
}

#[test]
fn block_parameters_taken_from_variables_are_read_every_scan() {
    // The simulation does not know bound parameters, so the module is checked on its own.
    let lib = library();
    let project =
        Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_param_var")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let at = |label: &str| built.watched.iter().position(|l| l == label).unwrap();
    let (chg, pid) = (at("chg.out"), at("pid.out"));
    let mut reports = Vec::new();
    for step in 0..14 {
        module.step(100).unwrap();
        if step == 0 {
            // kp = 2 from the variable, error 20 - 0: the output is 40 (the block's own kp is 1).
            assert_eq!(module.outputs()[pid], Word::float(40.0));
        }
        if module.outputs()[chg] == Word::int(1) {
            reports.push(step);
        }
    }
    // x grows by 1.5; the dead band 4 comes from the variable (the block's own is 1): a report
    // every third scan once the input has moved by more than 4.
    assert_eq!(reports, [3, 6, 9, 12]);
}

/// Modules that use what only a newer master can do say so in `needs`; the others need nothing.
#[test]
fn modules_list_what_they_need_from_the_master() {
    let lib = library();
    let needs = |dir: &str| {
        let project = Project::load(repo_path(dir)).unwrap();
        let program = Program::build(&project, &lib).unwrap();
        let mut needs = program.wasm_module(1).unwrap().needs;
        // Every module needs a master of ABI 5.
        let abi = needs.iter().position(|n| n == "abi5").expect("abi5");
        needs.remove(abi);
        needs
    };
    let fixtures = "crates/crab-sim/tests/fixtures";
    assert_eq!(needs(&format!("{fixtures}/wasm_trig")), ["math"]);
    assert_eq!(needs(&format!("{fixtures}/wasm_retain")), ["retain"]);
    assert_eq!(
        needs(&format!("{fixtures}/wasm_expander")),
        ["pcf_expander"]
    );
    // The float remainder (`mod`) is `fmodf` of the master (`crab.math`, op 4).
    assert_eq!(needs(&format!("{fixtures}/wasm_logic")), ["math"]);
    // Text to USB goes to the console of the master.
    assert!(needs("examples/selftest_logic3").contains(&"uart_console".to_owned()));
}

/// Module of the `wasm_retain_wear` fixture (retained variable `level` fed from the ADC).
fn wear_module(settle_period: Option<(u32, u32)>) -> McuModule {
    let lib = library();
    let mut project =
        Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_retain_wear")).unwrap();
    if let Some((settle_s, period_s)) = settle_period {
        project.config.retain = crab_core::RetainConfig { settle_s, period_s };
    }
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap()
}

fn read_adc(m: &mut McuModule, counts: i32) {
    m.io_mut().adc_in.insert(34, counts);
}

#[test]
fn retained_value_that_never_rests_is_written_once_per_period() {
    // Defaults: 5 s of rest, 600 s period. The reading changes on every scan for 30 minutes.
    let mut m = wear_module(None);
    for step in 0..18_000 {
        read_adc(&mut m, 1 + step % 4000);
        m.step(100).unwrap();
    }
    let writes = m.io().retain_writes;
    assert!((1..=4).contains(&writes), "{writes} writes in 30 minutes");
}

#[test]
fn burst_of_edits_is_written_once_after_the_last_one() {
    let mut m = wear_module(None);
    // Edits 2 s apart (less than the 5 s of rest), then silence.
    for edit in 1..=5 {
        read_adc(&mut m, 100 * edit);
        for _ in 0..20 {
            m.step(100).unwrap();
        }
        assert_eq!(
            m.io().retain_writes,
            0,
            "written in the middle of the burst"
        );
    }
    // 4 s since the last edit: not yet. After 5 s: written once.
    for _ in 0..20 {
        m.step(100).unwrap();
    }
    assert_eq!(m.io().retain_writes, 0);
    for _ in 0..15 {
        m.step(100).unwrap();
    }
    assert_eq!(m.io().retain_writes, 1);
    assert!(m.io().retain.values().any(|&v| v == 500));
    // Nothing more while the value stays.
    for _ in 0..1000 {
        m.step(100).unwrap();
    }
    assert_eq!(m.io().retain_writes, 1);
}

#[test]
fn value_that_returns_to_the_saved_one_is_not_written() {
    let mut m = wear_module(None);
    read_adc(&mut m, 300);
    for _ in 0..100 {
        m.step(100).unwrap();
    }
    assert_eq!(m.io().retain_writes, 1);
    // Away and back within the rest time: flash already holds the value.
    read_adc(&mut m, 900);
    for _ in 0..20 {
        m.step(100).unwrap();
    }
    read_adc(&mut m, 300);
    for _ in 0..(700 * 10) {
        m.step(100).unwrap();
    }
    assert_eq!(m.io().retain_writes, 1);
}

#[test]
fn project_and_variable_timing_overrides_are_used() {
    // No limit on the period, 1 s of rest: each separated edit is written.
    let mut m = wear_module(Some((1, 0)));
    for edit in 1..=3 {
        read_adc(&mut m, 100 * edit);
        for _ in 0..30 {
            m.step(100).unwrap();
        }
    }
    assert_eq!(m.io().retain_writes, 3);
}

const DAC_LOGIC: &str = r#"
[[block]]
id = "pot"
type = "analog_in"
pin = 34

[[block]]
id = "dac"
type = "analog_out"
pin = 25
on_fault = 2
fault_value = 77

[[link]]
from = "pot.out"
to = "dac.in"
"#;

fn dac_project() -> Project {
    let mut project = Project::load(repo_path("crates/crab-sim/tests/fixtures/wasm_hw")).unwrap();
    project.logic = toml::from_str(DAC_LOGIC).unwrap();
    project
}

#[test]
fn analog_out_clamps_the_code_and_asks_for_the_dac_capability() {
    let lib = library();
    let mut project = dac_project();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert_eq!(built.needs, ["abi5", "dac", "on_fault"]);
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.iter().any(|n| n == "dac_write"));
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    for (adc, code) in [(128, 128), (300, 255), (4095, 255), (0, 0)] {
        module.io_mut().adc_in.insert(34, adc);
        module.step(50).unwrap();
        assert_eq!(module.io().dac_out.get(&25), Some(&code), "adc {adc}");
    }
    // Fault bits: 3 (fixed code) in bits 9-10 and the code 77 in bits 16-23 of the pin argument.
    assert_eq!(module.io().on_fault.get(&25), Some(&3));

    // Default `on_fault`: no fault bits, so only the `dac` capability is needed.
    let dac = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "dac")
        .unwrap();
    dac.params.remove("on_fault");
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert_eq!(built.needs, ["abi5", "dac"]);
}

/// Board of the Modbus tests: UART1 at 19200 (the slave), UART2 at 9600 (the master).
fn modbus_project(logic: &str) -> Project {
    const BOARD: &str = "[project]\nname = \"modbus\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n\n\
        [[uart]]\nnumber = 1\nspeed = 19200\nformat = \"8N1\"\nrx = 25\ntx = 27\n\n\
        [[uart]]\nnumber = 2\nspeed = 9600\nformat = \"8N1\"\nrx = 16\ntx = 17\n";
    Project::from_sources("modbus", BOARD, logic, "").unwrap()
}

#[test]
fn modbus_rtu_goes_through_the_master() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "master"
type = "modbus_rtu_master"
uart = 2
period = "500ms"

[[block]]
id = "temp_dev"
type = "modbus_device"
master = "master"
unit = 10

[[block]]
id = "relay_dev"
type = "modbus_device"
master = "master"
unit = 11

[[block]]
id = "temp"
type = "modbus_tag"
device = "temp_dev"
table = "input"
kind = "float"
reg = 0

[[block]]
id = "relay"
type = "modbus_tag"
device = "relay_dev"
table = "coil"
kind = "bool"
reg = 0

[[block]]
id = "panel"
type = "modbus_rtu_slave"
uart = 1
address = 1

[[block]]
id = "panel_temp"
type = "modbus_tag"
device = "panel"
table = "input"
kind = "float"
reg = 0

[[block]]
id = "panel_relay"
type = "modbus_tag"
device = "panel"
table = "coil"
kind = "bool"
reg = 0

[[link]]
from = "temp.out_f"
to = "panel_temp.in_f"

[[link]]
from = "panel_relay.out_b"
to = "relay.in_b"
"#,
    );
    let mut project = project;
    for flag in [None, Some(false), Some(true)] {
        project.config.run.modbus_enabled = flag;
        project = Project::from_archive_bytes(&project.archive_bytes(&[]).unwrap(), "modbus.crab")
            .unwrap();
        let enabled = flag.unwrap_or(true);
        assert_eq!(project.config.run.modbus_enabled, flag);
        assert_eq!(project.config.board.fqbn, "esp32:esp32:esp32");
        let built = Program::build(&project, &lib)
            .unwrap()
            .wasm_module(1)
            .unwrap();
        assert_eq!(built.needs.iter().any(|s| s == "modbus"), enabled);
    }
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["modbus"]);
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    // Master read of the first device (key `(0 + 1) << 8`: a slave is named by its place in the
    // master's list; input table 1, float 1, master bit 8); the panel's coil is a slave read.
    let temp = (1 << 8, 1 | 1 << 4 | 1 << 8, 0);
    let coil = (0, 2 | 2 << 4, 0);
    module
        .io_mut()
        .modbus_in
        .insert(temp, 21.5f32.to_bits() as i32);
    module.io_mut().modbus_in.insert(coil, 1);
    module.io_mut().modbus_status.insert(1 << 8, 1);
    module.step(50).unwrap();
    let io = module.io();
    // Both roles are set up once, each list starting with its role (code 0) and ending with code 63.
    let roles: Vec<_> = io.modbus_cfg.iter().filter(|(c, _)| *c == 0).collect();
    assert_eq!(roles, [&(0, 1), &(0, 2)]);
    assert_eq!(io.modbus_cfg.iter().filter(|(c, _)| *c == 63).count(), 2);
    assert!(
        io.modbus_cfg.contains(&(2, 9600)),
        "master speed from UART2"
    );
    assert!(
        io.modbus_cfg.contains(&(2, 19200)),
        "slave speed from UART1"
    );
    // Two devices: slave blocks at 16 and 24 (unit, period, timeout, four table sizes).
    assert!(io.modbus_cfg.contains(&(7, 2)), "slave count");
    assert!(io.modbus_cfg.contains(&(16, 10)) && io.modbus_cfg.contains(&(24, 11)));
    assert!(io.modbus_cfg.contains(&(17, 500)), "period of the master");
    assert!(
        io.modbus_cfg.contains(&(20, 2)),
        "input table of unit 10: one float"
    );
    assert!(
        io.modbus_cfg.contains(&(29, 1)),
        "coil table of unit 11: one bit"
    );
    // The panel's own tables: input 2 (the temperature), coil 1 (the relay).
    assert!(io.modbus_cfg.contains(&(9, 2)), "panel input table");
    assert!(io.modbus_cfg.contains(&(10, 1)), "panel coil table");
    // The temperature goes to the panel's input registers, the relay command to unit 11.
    assert_eq!(io.modbus_out[&(0, 1 | 1 << 4, 0)], 21.5f32.to_bits() as i32);
    assert_eq!(io.modbus_out[&(2 << 8, 2 | 2 << 4 | 1 << 8, 0)], 1);
    let n = module.io().modbus_cfg.len();
    module.step(50).unwrap();
    assert_eq!(module.io().modbus_cfg.len(), n, "settings are sent once");
}

#[test]
fn modbus_tcp_master_goes_through_the_master() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "wifi"
type = "wifi"
ssid = "MyNetwork"

[[block]]
id = "master"
type = "modbus_tcp_master"
ip = "192.168.1.50"

[[block]]
id = "dev"
type = "modbus_device"
master = "master"
unit = 1

[[block]]
id = "alarm"
type = "modbus_tag"
device = "dev"
table = "discrete"
kind = "bool"
reg = 1

[[block]]
id = "button"
type = "digital_in"
pin = 13
pullup = true
inverted = true

[[block]]
id = "led_reg"
type = "modbus_tag"
device = "dev"
table = "coil"
kind = "bool"
reg = 0

[[block]]
id = "online_led"
type = "digital_out"
pin = 2

[[link]]
from = "button.out"
to = "led_reg.in_b"

[[link]]
from = "alarm.out_b"
to = "online_led.in"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(manifest.allow.contains(&"modbus".to_string()));
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    // The first device (key `1 << 8`), discrete table (3), bool (2), master (bit 8) and TCP (bit 9).
    let tcp = 1 << 8 | 1 << 9;
    module
        .io_mut()
        .modbus_in
        .insert((1 << 8, 3 | 2 << 4 | tcp, 1), 1);
    module.io_mut().modbus_status.insert(1 << 8, 1);
    module.step(50).unwrap();
    let io = module.io();
    assert!(io.modbus_cfg.contains(&(0, 3)), "TCP master role");
    assert!(io.modbus_cfg.contains(&(1, 0)), "Wi-Fi interface");
    assert!(io.modbus_cfg.contains(&(2, 502)), "port");
    // 192.168.1.50 with the first octet in the lowest byte.
    assert!(io
        .modbus_cfg
        .contains(&(3, i32::from_le_bytes([192, 168, 1, 50]))));
    assert!(io.modbus_cfg.contains(&(7, 1)), "one slave");
    assert!(io.modbus_cfg.contains(&(16, 1)), "Unit ID");
    assert!(
        io.modbus_cfg.contains(&(21, 1)),
        "coil table of the device: one bit"
    );
    assert!(
        io.modbus_cfg.contains(&(22, 2)),
        "discrete table: bits up to 1"
    );
    assert_eq!(io.modbus_cfg.iter().filter(|(c, _)| *c == 63).count(), 1);
    // The button is inverted with a pull-up: released reads as 1 on the coil.
    assert_eq!(io.modbus_out[&(1 << 8, 2 | 2 << 4 | tcp, 0)], 1);
}

#[test]
fn slave_table_sizes_come_from_the_tags() {
    let lib = library();
    // A float at holding register 0 takes two registers, an int at register 10 takes eleven.
    let project = modbus_project(
        r#"
[[block]]
id = "wifi"
type = "wifi"
ssid = "MyNetwork"

[[block]]
id = "slave"
type = "modbus_tcp_slave"

[[block]]
id = "zero"
type = "constant"
value = 0.0

[[block]]
id = "zero_i"
type = "float_to_int"

[[block]]
id = "hold_f"
type = "modbus_tag"
device = "slave"
table = "holding"
kind = "float"
reg = 0

[[block]]
id = "hold_i"
type = "modbus_tag"
device = "slave"
table = "holding"
kind = "int"
reg = 10

[[link]]
from = "zero.out"
to = "hold_f.in_f"

[[link]]
from = "zero.out"
to = "zero_i.in"

[[link]]
from = "zero_i.out"
to = "hold_i.in"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    let io = module.io();
    // Holding (8) from the tags, the other tables are empty.
    assert!(
        io.modbus_cfg.contains(&(8, 11)),
        "holding is the farthest tag"
    );
    assert!(io.modbus_cfg.contains(&(9, 0)), "input");
    assert!(io.modbus_cfg.contains(&(10, 0)), "coil");
    assert!(io.modbus_cfg.contains(&(11, 0)), "discrete");
}

#[test]
fn float_write_with_swap_sets_bit_ten() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "wifi"
type = "wifi"
ssid = "MyNetwork"

[[block]]
id = "slave"
type = "modbus_tcp_slave"

[[block]]
id = "zero"
type = "constant"
value = 0.0

[[block]]
id = "swapped"
type = "modbus_tag"
device = "slave"
table = "holding"
kind = "float"
reg = 0
swap = true

[[block]]
id = "plain"
type = "modbus_tag"
device = "slave"
table = "holding"
kind = "float"
reg = 2

[[link]]
from = "zero.out"
to = "swapped.in_f"

[[link]]
from = "zero.out"
to = "plain.in_f"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    let io = module.io();
    // Holding (0), float (1 << 4), TCP (bit 9), and bit 10 for the swapped words.
    let tcp = 1 << 4 | 1 << 9;
    assert!(
        io.modbus_out.contains_key(&(0, tcp | 1 << 10, 0)),
        "swap bit"
    );
    assert!(
        io.modbus_out.contains_key(&(0, tcp, 2)),
        "no swap bit without swap"
    );
    assert!(!io.modbus_out.contains_key(&(0, tcp, 0)));
}

/// Two devices of one TCP master at two addresses: each device's IP goes to code 272 + 2n and its
/// port to 273 + 2n (0 is the master's address).
#[test]
fn tcp_devices_send_their_own_address() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "wifi"
type = "wifi"
ssid = "MyNetwork"

[[block]]
id = "master"
type = "modbus_tcp_master"
ip = "192.168.1.50"
slaves = 2

[[block]]
id = "a"
type = "modbus_device"
master = "master"
unit = 1
ip = "192.168.0.10"
port = 0

[[block]]
id = "b"
type = "modbus_device"
master = "master"
unit = 1
ip = "192.168.0.11"
port = 1502

[[block]]
id = "button"
type = "digital_in"
pin = 13
pullup = true
inverted = true

[[block]]
id = "tag_a"
type = "modbus_tag"
device = "a"
table = "coil"
kind = "bool"
reg = 0

[[block]]
id = "tag_b"
type = "modbus_tag"
device = "b"
table = "coil"
kind = "bool"
reg = 0

[[link]]
from = "button.out"
to = "tag_a.in_b"

[[link]]
from = "button.out"
to = "tag_b.in_b"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    let io = module.io();
    assert!(io.modbus_cfg.contains(&(7, 2)), "two slaves");
    assert!(io
        .modbus_cfg
        .contains(&(3, i32::from_le_bytes([192, 168, 1, 50]))));
    assert!(io
        .modbus_cfg
        .contains(&(272, i32::from_le_bytes([192, 168, 0, 10]))));
    assert!(
        io.modbus_cfg.contains(&(273, 0)),
        "first device: master's port"
    );
    assert!(io
        .modbus_cfg
        .contains(&(274, i32::from_le_bytes([192, 168, 0, 11]))));
    assert!(
        io.modbus_cfg.contains(&(275, 1502)),
        "second device: own port"
    );
}

/// A device IP that is not a dotted quad gives no module.
#[test]
fn tcp_device_with_bad_ip_is_refused() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "wifi"
type = "wifi"
ssid = "MyNetwork"

[[block]]
id = "master"
type = "modbus_tcp_master"

[[block]]
id = "a"
type = "modbus_device"
master = "master"
unit = 1
ip = "192.168.0"

[[block]]
id = "button"
type = "digital_in"
pin = 13
pullup = true
inverted = true

[[block]]
id = "tag_a"
type = "modbus_tag"
device = "a"
table = "coil"
kind = "bool"
reg = 0

[[link]]
from = "button.out"
to = "tag_a.in_b"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let error = program
        .wasm_module(1)
        .expect_err("a device IP that is not a dotted quad gives no module")
        .to_string();
    assert!(
        error.contains("адрес slave «a» должен быть вида 192.168.1.10"),
        "{error}"
    );
}

/// An RTU master sends no device addresses, even when the devices carry them.
#[test]
fn rtu_devices_send_no_address() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "master"
type = "modbus_rtu_master"
uart = 2

[[block]]
id = "a"
type = "modbus_device"
master = "master"
unit = 5
ip = "10.0.0.5"
port = 1502

[[block]]
id = "button"
type = "digital_in"
pin = 13
pullup = true
inverted = true

[[block]]
id = "tag_a"
type = "modbus_tag"
device = "a"
table = "coil"
kind = "bool"
reg = 0

[[link]]
from = "button.out"
to = "tag_a.in_b"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    let io = module.io();
    assert!(io.modbus_cfg.contains(&(16, 5)), "the device is polled");
    assert!(
        !io.modbus_cfg.iter().any(|(c, _)| (272..336).contains(c)),
        "no address codes for RTU: {:?}",
        io.modbus_cfg
    );
}

/// A tag with both an output and an input connected is refused before the module is built.
#[test]
fn tag_with_both_directions_is_refused() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "wifi"
type = "wifi"
ssid = "MyNetwork"

[[block]]
id = "slave"
type = "modbus_tcp_slave"

[[block]]
id = "btn"
type = "digital_in"
pin = 13
pullup = true
inverted = true

[[block]]
id = "both"
type = "modbus_tag"
device = "slave"
table = "coil"
kind = "bool"
reg = 0

[[block]]
id = "led"
type = "digital_out"
pin = 2

[[link]]
from = "btn.out"
to = "both.in_b"

[[link]]
from = "both.out_b"
to = "led.in"
"#,
    );
    // The schema check of the generator does not know the Modbus rules: the module generator
    // refuses the tag itself (the editor's check reports it earlier, see `check::modbus`).
    let program = Program::build(&project, &lib).unwrap();
    let error = program
        .wasm_module(1)
        .expect_err("a tag that reads and writes gives no module")
        .to_string();
    assert!(error.contains("читается и записывается"), "{error}");
}

/// Two devices of one master: each slave block gets its own unit and table sizes.
#[test]
fn master_with_two_devices_sets_two_slaves() {
    let lib = library();
    let project = modbus_project(
        r#"
[[block]]
id = "master"
type = "modbus_rtu_master"
uart = 2

[[block]]
id = "a"
type = "modbus_device"
master = "master"
unit = 5

[[block]]
id = "b"
type = "modbus_device"
master = "master"
unit = 6

[[block]]
id = "ta"
type = "modbus_tag"
device = "a"
table = "coil"
kind = "bool"
reg = 3

[[block]]
id = "tb"
type = "modbus_tag"
device = "b"
table = "discrete"
kind = "bool"
reg = 7

[[block]]
id = "sink_a"
type = "digital_out"
pin = 2

[[block]]
id = "sink_b"
type = "digital_out"
pin = 4

[[link]]
from = "ta.out_b"
to = "sink_a.in"

[[link]]
from = "tb.out_b"
to = "sink_b.in"
"#,
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(50).unwrap();
    let io = module.io();
    assert!(io.modbus_cfg.contains(&(7, 2)), "two slaves");
    // Unit 5 at 16: coil size 4 (bit 3 + 1) at 16 + 3 + 2; unit 6 at 24: discrete size 8 at 24 + 3 + 3.
    assert!(io.modbus_cfg.contains(&(16, 5)) && io.modbus_cfg.contains(&(21, 4)));
    assert!(io.modbus_cfg.contains(&(24, 6)) && io.modbus_cfg.contains(&(30, 8)));
    assert!(
        io.modbus_cfg.contains(&(17, 1000)),
        "period default of the master"
    );
}

/// The counter in the count, sawtooth and triangle modes (with and without reset) gives the same
/// numbers in the module as in the simulation.
#[test]
fn counter_modes_match_the_simulation() {
    compare(
        "crates/crab-sim/tests/fixtures/wasm_counter_modes",
        7,
        400,
        20,
    );
    compare(
        "crates/crab-sim/tests/fixtures/wasm_counter_modes",
        7,
        300,
        90,
    );
}

#[test]
fn zigbee_reset_requires_low_and_wins_over_join() {
    let lib = library();
    let board = "[project]\nname = \"zigbee\"\n\n[board]\nfqbn = \"esp32:esp32:esp32c6\"\n";
    let logic = r#"
[[block]]
id = "zb_net"
type = "zigbee_join"
[[block]]
id = "join_input"
type = "digital_in"
pin = 3
[[block]]
id = "reset_input"
type = "digital_in"
pin = 4
[[link]]
from = "join_input.out"
to = "zb_net.join"
[[link]]
from = "reset_input.out"
to = "zb_net.reset"
"#;
    let project = Project::from_sources("zigbee", board, logic, "").unwrap();
    let prepared = crab_codegen::prepare(&project, &lib);
    let built = Program::build(&prepared, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    for (join, reset, expected_joins, expected_resets) in [
        (1, 1, 0, 0),
        (1, 1, 0, 0),
        (0, 0, 0, 0),
        (1, 1, 0, 1),
        (1, 1, 0, 1),
        (1, 0, 0, 1),
        (0, 0, 0, 1),
        (1, 0, 1, 1),
        (0, 1, 1, 2),
    ] {
        module.io_mut().gpio_in.insert(3, join);
        module.io_mut().gpio_in.insert(4, reset);
        module.step(20).unwrap();
        assert_eq!(module.io().zigbee_joins, expected_joins);
        assert_eq!(module.io().zigbee_resets, expected_resets);
    }
}

#[test]
fn zigbee_sensor_probe_keeps_four_sensor_instances_independent() {
    let lib = library();
    let project = Project::load(repo_path(
        "crates/crab-sim/tests/fixtures/wasm_zigbee_sensor_pins",
    ))
    .unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert!(built.needs.iter().any(|name| name == "zbsensorcfg1"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.io_mut().adc_in.insert(0, 2345);
    module.io_mut().adc_in.insert(1, 982);
    module.io_mut().gpio_in.insert(3, 1);
    module.io_mut().gpio_in.insert(4, 0);
    module.step(20).unwrap();
    assert_eq!(
        module.io().zigbee_sensors,
        [Some(2345), Some(982), Some(1), Some(0), None, None]
    );
    assert_eq!(module.io().zigbee_sensor_mask, 15);
    module.io_mut().adc_in.insert(1, 1500);
    module.io_mut().gpio_in.insert(4, 1);
    module.step(20).unwrap();
    assert_eq!(
        module.io().zigbee_sensors,
        [Some(2345), Some(1500), Some(1), Some(1), None, None]
    );
}

#[test]
fn zigbee_sensor_probe_rejects_duplicate_endpoint() {
    let lib = library();
    let folder = repo_path("examples/zigbee_c6_sensor_probe");
    let toml = std::fs::read_to_string(folder.join("project.toml")).unwrap();
    let logic = std::fs::read_to_string(folder.join("logic.toml"))
        .unwrap()
        .replace("\r\n", "\n");
    let logic = logic.replace(
        "id = \"sensor1\"\ntype = \"zigbee_sensor_probe\"\nprofile = 0\nslot = 2",
        "id = \"sensor1\"\ntype = \"zigbee_sensor_probe\"\nprofile = 0\nslot = 1",
    );
    let project = Project::from_sources("duplicate", &toml, &logic, "").unwrap();
    let report = crab_core::check::check_project(&project, &lib);
    assert!(
        format!("{report:?}").contains("Zigbee endpoint 11 is already used"),
        "{report:?}"
    );
}

#[test]
fn sparkplug_ncmd_output_is_invalid_until_receive_and_pulses_once() {
    let project = Project::load(repo_path("examples/sparkplug_c6_ncmd")).unwrap();
    let built = Program::build(&project, &library())
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert!(built.needs.iter().any(|need| need == "sparkplug_ncmd"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let id = |name: &str| built.watched.iter().position(|s| s == name).unwrap();
    let at = |m: &McuModule, name: &str| m.outputs()[id(name)];
    module.step(10).unwrap();
    assert_eq!(at(&module, "setpoint.valid"), Word::int(0));
    assert_eq!(at(&module, "setpoint.received"), Word::int(0));
    assert_eq!(module.io().sp_cmd_specs.len(), 2);
    let slot = |name: &str, kind: i32| {
        module
            .io()
            .sp_cmd_specs
            .iter()
            .position(|(n, k)| n == name && *k == kind)
            .unwrap() as i32
    };
    let setpoint = slot("Setpoint", 1);
    let mode = slot("Mode", 3);
    module
        .io_mut()
        .sp_cmd_mailbox
        .insert(setpoint, (-17i32).to_le_bytes().to_vec());
    module.step(10).unwrap();
    assert_eq!(at(&module, "setpoint.valid"), Word::int(1));
    assert_eq!(at(&module, "setpoint.received"), Word::int(1));
    assert_eq!(at(&module, "setpoint.value_int"), Word::int(-17));
    module.step(10).unwrap();
    assert_eq!(at(&module, "setpoint.received"), Word::int(0));
    assert_eq!(at(&module, "setpoint.value_int"), Word::int(-17));
    assert_eq!(at(&module, "mode.valid"), Word::int(0));
    module
        .io_mut()
        .sp_cmd_mailbox
        .insert(mode, b"AUTO".to_vec());
    module.step(10).unwrap();
    assert_eq!(at(&module, "mode.valid"), Word::int(1));
    assert_eq!(at(&module, "mode.received"), Word::int(1));
    assert_eq!(at(&module, "len.out"), Word::int(4));
    module.step(10).unwrap();
    assert_eq!(at(&module, "mode.received"), Word::int(0));
    assert_eq!(at(&module, "len.out"), Word::int(4));
    module.io_mut().sp_cmd_mailbox.insert(mode, Vec::new());
    module.step(10).unwrap();
    assert_eq!(at(&module, "mode.received"), Word::int(1));
    assert_eq!(at(&module, "len.out"), Word::int(0));
}

#[test]
fn zigbee_sensor_inventory_preserves_legacy_and_only_declares_configured_endpoints() {
    let lib = library();
    let folder = repo_path("examples/zigbee_c6_sensor_probe");
    let config = std::fs::read_to_string(folder.join("project.toml")).unwrap();
    for (logic, mask) in [
        ("[[block]]\nid = \"network\"\ntype = \"zigbee_join\"\n", 0),
        ("[[block]]\nid = \"network\"\ntype = \"zigbee_join\"\n[[block]]\nid = \"contact\"\ntype = \"zigbee_sensor_probe\"\nprofile = 1\nslot = 2\n", 8),
    ] {
        let project = Project::from_sources("sensor-inventory", &config, logic, "").unwrap();
        let built = Program::build(&project, &lib).unwrap().wasm_module(1).unwrap();
        assert_eq!(built.needs.iter().any(|cap| cap == "zbsensorcfg1"), mask != 0);
        let manifest = Manifest::parse(&built.manifest).unwrap();
        let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
        module.step(20).unwrap();
        assert_eq!(module.io().zigbee_sensor_mask, mask);
    }
}

#[test]
fn zigbee_demo_uses_virtual_values_without_gpio_or_adc() {
    let project = Project::load(repo_path("examples/zigbee_c6_sensor_probe")).unwrap();
    let built = Program::build(&project, &library())
        .unwrap()
        .wasm_module(1)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert!(!manifest
        .allow
        .iter()
        .any(|name| matches!(name.as_str(), "adc_read" | "gpio_read" | "gpio_write")));
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(20).unwrap();
    assert_eq!(module.io().zigbee_sensor_mask, 15);
    assert_eq!(
        module.io().zigbee_sensors,
        [Some(2345), Some(1987), Some(1), Some(0), None, None]
    );
}

#[test]
fn zigbee_temperature_device_profile_requires_new_master_and_rejects_light() {
    let lib = library();
    let folder = repo_path("examples/zigbee_c6_temperature_only");
    let project = Project::load(&folder).unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert!(built.needs.iter().any(|cap| cap == "zbprofile1"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(20).unwrap();
    assert_eq!(module.io().zigbee_sensor_mask, 17);
    assert_eq!(
        module.io().zigbee_sensors,
        [Some(2345), None, None, None, None, None]
    );
    let config = std::fs::read_to_string(folder.join("project.toml")).unwrap();
    let logic = std::fs::read_to_string(folder.join("logic.toml")).unwrap();
    for incompatible in [
        logic.clone() + "\n[[block]]\nid = \"bad\"\ntype = \"zigbee_on_off\"\n",
        logic.replace("profile = 0", "profile = 1"),
    ] {
        let project = Project::from_sources("mismatch", &config, &incompatible, "").unwrap();
        assert!(
            format!("{:?}", crab_core::check::check_project(&project, &lib))
                .contains("несовместимы")
        );
    }
}

#[test]
fn zigbee_thermostat_combines_with_temperature_and_motion_sensors() {
    let lib = library();
    let folder = repo_path("examples/zigbee_c6_thermostat");
    let config = std::fs::read_to_string(folder.join("project.toml")).unwrap();
    let logic = r#"
[[block]]
id = "network"
type = "zigbee_join"
device_profile = 2
therm_min = 1000
therm_max = 3500

[[block]]
id = "temp"
type = "zigbee_sensor_probe"
profile = 0
slot = 1
[block.const]
temp_centi = 2150

[[block]]
id = "motion"
type = "zigbee_sensor_probe"
profile = 2
slot = 1
[block.const]
motion = true
"#;
    let project = Project::from_sources("combined-zb", &config, logic, "").unwrap();
    let report = crab_core::check::check_project(&project, &lib);
    assert!(
        !report.has_errors(),
        "combined thermostat + temp + motion should pass check: {report:?}"
    );
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert!(built.needs.iter().any(|c| c == "zbtherm1"));
    assert!(built.needs.iter().any(|c| c == "zbsensorcfg1"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(20).unwrap();
    // THERM_PROFILE (32) | temp slot 1 (1) | motion slot 1 (64) = 97
    assert_eq!(module.io().zigbee_sensor_mask, 32 | 1 | 64);
    assert_eq!(module.io().therm_bounds, 1000 | (3500 << 16));
    assert_eq!(
        module.io().zigbee_sensors,
        [Some(2150), None, None, None, Some(1), None]
    );
}

#[test]
fn zigbee_thermostat_routes_only_requests_without_physical_actuation() {
    let project = Project::load(repo_path("examples/zigbee_c6_thermostat")).unwrap();
    let built = Program::build(&project, &library())
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert!(built.needs.iter().any(|c| c == "zbtherm1"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["net"]);
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let reading = |m: &McuModule, name: &str| {
        m.outputs()[built.watched.iter().position(|s| s == name).unwrap()]
    };
    module.step(20).unwrap();
    assert_eq!(module.io().zigbee_sensor_mask, 32);
    assert_eq!(module.io().therm_measured, 2345);
    assert_eq!(
        reading(&module, "network.therm_mode_received"),
        Word::int(0)
    );
    assert_eq!(reading(&module, "network.therm_setpoint"), Word::int(-1));
    module.io_mut().therm_mode_request = Some(4);
    module.io_mut().therm_setpoint_request = Some(2345);
    module.step(20).unwrap();
    assert_eq!(
        reading(&module, "network.therm_mode_received"),
        Word::int(1)
    );
    assert_eq!(reading(&module, "network.therm_heat"), Word::int(1));
    assert_eq!(reading(&module, "network.therm_setpoint"), Word::int(2345));
    module.io_mut().therm_mode_request = Some(3);
    module.io_mut().therm_setpoint_request = Some(3001);
    module.step(20).unwrap();
    assert_eq!(
        reading(&module, "network.therm_mode_received"),
        Word::int(0)
    );
    assert_eq!(reading(&module, "network.therm_setpoint"), Word::int(-1));
    module.io_mut().therm_mode_request = Some(0);
    module.step(20).unwrap();
    assert_eq!(
        reading(&module, "network.therm_mode_received"),
        Word::int(1)
    );
    assert_eq!(reading(&module, "network.therm_heat"), Word::int(0));
}

#[test]
fn zigbee_thermostat_6000_requires_explicit_upper_bound() {
    let dir = repo_path("examples/zigbee_c6_thermostat");
    let config = std::fs::read_to_string(dir.join("project.toml")).unwrap();
    let logic = std::fs::read_to_string(dir.join("logic.toml"))
        .unwrap()
        .replace("2345.0", "4550.0");
    for (override_param, want) in [("", -1), ("\ntherm_max = 6000", 6000)] {
        let logic = logic.replace(
            "device_profile = 2",
            &format!("device_profile = 2{override_param}"),
        );
        let p = Project::from_sources("thermostat-range", &config, &logic, "").unwrap();
        let built = Program::build(&p, &library())
            .unwrap()
            .wasm_module_with(1, true)
            .unwrap();
        let manifest = Manifest::parse(&built.manifest).unwrap();
        let mut m = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
        m.io_mut().therm_setpoint_request = Some(6000);
        m.step(20).unwrap();
        assert_eq!(m.io().therm_measured, 4550);
        let slot = built
            .watched
            .iter()
            .position(|s| s == "network.therm_setpoint")
            .unwrap();
        assert_eq!(m.outputs()[slot], Word::int(want));
    }
}

#[test]
fn zigbee_thermostat_held_is_opt_in_and_requires_fresh_heat_after_leave() {
    let lib = library();
    let dir = repo_path("examples/zigbee_c6_thermostat");
    let project = Project::load(&dir).unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert!(built.needs.iter().any(|cap| cap == "zbthermhold1"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut m = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let held = built
        .watched
        .iter()
        .position(|l| l == "network.therm_heat_state")
        .unwrap();
    let pulse = built
        .watched
        .iter()
        .position(|l| l == "network.therm_mode_received")
        .unwrap();
    for (joined, request, want_held, want_pulse) in [
        (true, None, false, false),
        (true, Some(4), true, true),
        (true, None, true, false),
        (false, None, false, false),
        (true, None, false, false),
        (true, Some(4), true, true),
        (true, Some(0), false, true),
    ] {
        m.io_mut().zigbee_joined = joined;
        m.io_mut().therm_mode_request = request;
        m.step(20).unwrap();
        assert_eq!(m.outputs()[held], Word::int(i32::from(want_held)));
        assert_eq!(m.outputs()[pulse], Word::int(i32::from(want_pulse)));
    }
    let config = std::fs::read_to_string(dir.join("project.toml")).unwrap();
    let logic = std::fs::read_to_string(dir.join("logic.toml"))
        .unwrap()
        .replace("therm_held_mode = 1", "");
    let old = Project::from_sources("legacy-thermostat", &config, &logic, "").unwrap();
    let old = Program::build(&old, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    assert!(!old.needs.iter().any(|cap| cap == "zbthermhold1"));
    assert!(!old
        .watched
        .iter()
        .any(|port| port.ends_with("therm_heat_state")));
    assert!(old
        .watched
        .iter()
        .any(|port| port.ends_with("therm_mode_received")));
}

#[test]
fn zigbee_thermostat_local_setpoint_is_opt_in_and_only_submitted_on_source_change() {
    let dir = repo_path("examples/zigbee_c6_thermostat");
    let config = std::fs::read_to_string(dir.join("project.toml")).unwrap();
    let base = std::fs::read_to_string(dir.join("logic.toml")).unwrap();
    let opt = base.replace(
        "device_profile = 2",
        "device_profile = 2\ntherm_share_setpoint = 1",
    );
    let wired = format!("{opt}\n[[block]]\nid = \"local\"\ntype = \"analog_in\"\npin = 1\n\n[[link]]\nfrom = \"local.out\"\nto = \"network.therm_local_setpoint\"\n");
    let build = |logic: &str| {
        let p = Project::from_sources("local-setpoint", &config, logic, "").unwrap();
        Program::build(&p, &library())
            .unwrap()
            .wasm_module_with(1, true)
            .unwrap()
    };
    let old = build(&base);
    let unconnected = build(&opt);
    assert!(!old.needs.iter().any(|c| c == "zbthermset1"));
    assert!(!unconnected.needs.iter().any(|c| c == "zbthermset1"));
    assert_eq!(old.wasm, unconnected.wasm);
    let built = build(&wired);
    assert!(built.needs.iter().any(|c| c == "zbthermset1"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut m = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let request = built
        .watched
        .iter()
        .position(|l| l == "network.therm_setpoint")
        .unwrap();
    for (input, remote, want_request, ops) in [
        (2150, None, -1, 1),
        (2150, None, -1, 1),
        (2150, Some(2400), 2400, 1),
        (2150, None, -1, 1),
        (2400, None, -1, 2),
        (2450, None, -1, 3),
        (2450, None, -1, 3),
    ] {
        m.io_mut().adc_in.insert(1, input);
        m.io_mut().therm_setpoint_request = remote;
        m.step(20).unwrap();
        assert_eq!(m.outputs()[request], Word::int(want_request));
        assert_eq!(m.io().therm_local_setpoints.len(), ops);
    }
    assert_eq!(m.io().therm_local_setpoints, [2150, 2400, 2450]);
}

#[test]
fn zigbee_virtual_sparse_slots_reach_wasm() {
    let lib = library();
    let board = r#"
[project]
name="virtual"
[board]
fqbn="esp32:esp32:esp32c6"
[[zigbee_device]]
id="a"
name="A"
kind="plug"
slot=1
[[zigbee_device]]
id="b"
name="B"
kind="temp"
slot=3
"#;
    let logic = r#"
[[block]]
id="network"
type="zigbee_join"
[[block]]
id="socket"
type="zigbee_on_off"
device="a"
endpoint=16
[[block]]
id="sensor"
type="zigbee_sensor_probe"
device="b"
endpoint=16
[block.const]
temp_centi=23.45
"#;
    let project = Project::from_sources("virtual", board, logic, "").unwrap();
    let prepared = crab_codegen::prepare(&project, &lib);
    let built = Program::build(&prepared, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert!(built.needs.iter().any(|s| s == "zbvirtual2"));
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, 0).unwrap();
    module.step(20).unwrap();
    // Version 2 uses four bits per slot: slot 1 plug, slot 3 temperature.
    assert_eq!(module.io().zigbee_inventory, [0x3020, i32::MIN, i32::MIN]);
    assert_eq!(module.io().zigbee_channels.get(&64), Some(&2345));
}

#[test]
fn conditional_variable_writers_share_state_in_order_in_simulation_and_wasm() {
    let lib = library();
    let project = Project::from_sources(
        "status",
        "[project]\nname = \"status\"\n[board]\nfqbn = \"esp32:esp32:esp32\"\n",
        r#"
[[var]]
name = "status"
type = "bool"
[[block]]
id = "reader"
type = "var_get"
var = "status"
[[block]]
id = "value"
type = "digital_in"
pin = 4
[[block]]
id = "enable"
type = "digital_in"
pin = 5
[[block]]
id = "on_change"
type = "var_set"
var = "status"
write_on_change = true
[[block]]
id = "enabled"
type = "var_set"
var = "status"
write_enable = true
const = { in = true }
[[link]]
from = "value.out"
to = "on_change.in"
[[link]]
from = "enable.out"
to = "enabled.en"
"#,
        "",
    )
    .unwrap();
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module_with(1, true)
        .unwrap();
    let watched = built
        .watched
        .iter()
        .position(|p| p == "reader.out")
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    let mut sim = Simulation::new(&project.logic, &lib).unwrap();
    for (value, en, expected) in [
        (0, 1, 1), // Both write: the later writer wins.
        (0, 0, 1), // The earlier writer does not repeat an unchanged value.
        (1, 0, 1),
        (0, 0, 0),
        (1, 0, 1),
        (0, 1, 1), // Conflict after initialization: same priority.
        (0, 0, 1),
    ] {
        module.io_mut().gpio_in.insert(4, value);
        module.io_mut().gpio_in.insert(5, en);
        sim.set_pin_level(4, f64::from(value));
        sim.set_pin_level(5, f64::from(en));
        sim.step(10).unwrap();
        module.step(10).unwrap();
        assert_eq!(module.outputs()[watched], Word::int(expected));
        assert_eq!(sim.output("reader", "out"), Some(f64::from(expected)));
    }
}
