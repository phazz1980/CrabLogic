//! Sheets as modules: the border between sheets (tags) and the errors.

use std::path::PathBuf;

use crab_codegen::{GroupError, Program, SheetError, TagKind};
use crab_core::{Library, ParamValue, Project};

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

fn background() -> Project {
    Project::load(repo_path("examples/background")).unwrap()
}

#[test]
fn border_of_two_sheets() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let program = Program::build(&project, &lib).unwrap();
    assert_eq!(program.sheets(), vec![1, 2]);

    // The variable (used on both sheets, written on 2) comes first, then press.out.
    let table = program.tag_table();
    assert_eq!(table.len(), 2);
    assert_eq!(table[0].kind, TagKind::Var("Нажатий всего".into()));
    assert_eq!(table[0].owner, 2);
    assert_eq!(table[1].kind, TagKind::Signal("press.out".into()));
    assert_eq!(table[1].owner, 2);

    let back = program.sheet_module(2).unwrap();
    assert!(back.name.len() <= 15 && !back.name.is_empty());
    assert_eq!(back.blocks.len(), 6);
    assert!(back.locals.is_empty());
    assert_eq!(back.tags.len(), 2);
    assert!(back.tags[0].reads && back.tags[0].writes);
    assert_eq!(back.tags[0].init, Some(ParamValue::Float(0.0)));
    assert!(!back.tags[1].reads && back.tags[1].writes);

    let main = program.sheet_module(1).unwrap();
    assert_eq!(main.name, "sheet1");
    assert_eq!(main.blocks.len(), 4);
    assert_eq!(main.tags.len(), 2);
    assert!(main
        .tags
        .iter()
        .all(|t| t.reads && !t.writes && t.init.is_none()));

    // No block belongs to both sheets.
    assert!(main.blocks.iter().all(|b| !back.blocks.contains(b)));
}

#[test]
fn variable_on_one_sheet_stays_local() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    // The readers move to the sheet of the writer: the variable no longer crosses the border.
    for id in ["shown", "reached", "led"] {
        project.layout.blocks.get_mut(id).unwrap().sheet = 2;
    }
    let program = Program::build(&project, &lib).unwrap();
    let table = program.tag_table();
    assert_eq!(table.len(), 1);
    assert_eq!(table[0].kind, TagKind::Signal("press.out".into()));
    let back = program.sheet_module(2).unwrap();
    assert_eq!(back.locals.len(), 1);
    assert_eq!(back.locals[0].name, "Нажатий всего");
}

#[test]
fn retained_number_is_kept_in_the_module() {
    // Numbers and flags are kept in flash by the master; only texts are refused.
    let lib = library();
    let project = background();
    let program = Program::build(&project, &lib).unwrap();
    let module = program.sheet_module(2).unwrap();
    // The variable crosses the sheets, so the owner (this sheet) restores and saves it.
    assert!(module.tags.iter().any(|t| {
        t.init.is_some() && t.tag.kind == TagKind::Var("Нажатий всего".into())
    }));
    assert!(program
        .wasm_module(2)
        .unwrap()
        .manifest
        .contains("\"retain\""));
}

#[test]
fn empty_sheet_is_refused() {
    let lib = library();
    let project = background();
    let program = Program::build(&project, &lib).unwrap();
    assert_eq!(program.sheet_module(7).unwrap_err(), SheetError::Empty(7));
}

#[test]
fn pins_become_imports_and_rights() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    assert!(
        built.manifest.contains("allow = [\"gpio_write\"]"),
        "{}",
        built.manifest
    );
}

#[test]
fn unsupported_block_is_refused_with_its_name() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    // One chip used from two sheets: its word cannot be shared between modules.
    for id in ["blink_led", "button"] {
        project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == id)
            .unwrap()
            .expander = Some("pcf".into());
    }
    project.logic.expanders.push(crab_core::expander::Expander {
        id: "pcf".into(),
        chip: crab_core::ExpanderChip::Pcf8575,
        address: 0x20,
        sda: -1,
        scl: -1,
        period: "20ms".into(),
    });
    let program = Program::build(&project, &lib).unwrap();
    let err = program.wasm_module(1).unwrap_err().to_string();
    assert!(
        err.contains("blink_led") && err.contains("не поддержан"),
        "{err}"
    );
}

/// The `crab.mem` section of a module: bytes of memory it needs (`specs/mcu-memory`).
fn mem_section(wasm: &[u8]) -> u32 {
    let name = crab_codegen::wasm::MEM_SECTION.as_bytes();
    let at = wasm
        .windows(name.len())
        .position(|w| w == name)
        .expect("no crab.mem section")
        + name.len();
    u32::from_le_bytes(wasm[at..at + 4].try_into().unwrap())
}

#[test]
fn module_tells_the_memory_it_needs() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let program = Program::build(&project, &lib).unwrap();
    // No strings: no memory at all.
    assert_eq!(mem_section(&program.wasm_module(1).unwrap().wasm), 0);

    // MQTT topics are text: the module needs a few hundred bytes, far below the 64 KB page.
    let project = Project::load(repo_path("examples/mqtt_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let mem = mem_section(&program.wasm_module(1).unwrap().wasm);
    assert!(mem > 64 && mem < 4096, "{mem}");
    assert_eq!(mem % 16, 0);
}

#[test]
fn deployed_dashboard_uses_the_schema_numeric_mode() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/web_wasm")).unwrap();
    for integer in [true, false] {
        project
            .set_param(&lib, "inp", "integer", Some(ParamValue::Bool(integer)))
            .unwrap();
        project.dashboard = Some(serde_json::json!({
            "widgets": [{ "id": "inp", "type": "setpoint", "props": {"integer": !integer, "label": "Keep"} }]
        }).to_string());
        let program = Program::build(&project, &lib).unwrap();
        let wasm = program.wasm_module(1).unwrap().wasm;
        let expected = format!(r#""props":{{"integer":{integer},"label":"Keep"}}"#);
        assert!(wasm
            .windows(expected.len())
            .any(|bytes| bytes == expected.as_bytes()));
    }
}

/// ABI 4: `step` and the back edge of every loop spend fuel and call `crab.yield` when it runs
/// out. The module of `examples/text_wasm` (reading a UART line loops) is kept as a WAT snapshot;
/// to accept changes run `UPDATE_SNAPSHOTS=1 cargo test` and review the diff in git.
#[test]
fn module_with_a_loop_spends_fuel() {
    let lib = library();
    let project = Project::load(repo_path("examples/text_wasm")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module(1).unwrap();
    assert!(built.manifest.contains("abi = 5"), "{}", built.manifest);
    let text = wasmprinter::print_bytes(&built.wasm).unwrap();
    assert!(text.contains("(import \"crab\" \"yield\" (func"), "{text}");
    let after_loop = text.split_once("loop").expect("a loop").1;
    let yield_in_loop = after_loop.find("call 6").expect("yield in the loop");
    assert!(yield_in_loop < after_loop.find("br_if").unwrap_or(usize::MAX));

    let path = repo_path("crates/crab-codegen/tests/snapshots/text_wasm.module.wat");
    let expected = std::fs::read_to_string(&path)
        .ok()
        .map(|s| s.replace("\r\n", "\n"));
    if expected.as_deref() == Some(text.as_str()) {
        return;
    }
    if expected.is_none() || std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &text).unwrap();
        eprintln!("снимок записан: {}", path.display());
        return;
    }
    panic!("модуль отличается от снимка {}", path.display());
}

/// Modules for the AOT tests: no hardware, retained tags, text and hardware imports.
fn aot_samples() -> Vec<crab_codegen::WasmModule> {
    let lib = library();
    ["background", "text_wasm", "mqtt_wasm", "selftest_logic2"]
        .iter()
        .map(|name| {
            let project = Project::load(repo_path(&format!("examples/{name}"))).unwrap();
            let program = Program::build(&project, &lib).unwrap();
            program.wasm_module(1).unwrap()
        })
        .collect()
}

/// (imports, defined functions, export indices, `call` targets per function body).
type Shape = (u32, u32, Vec<(String, u32)>, Vec<Vec<u32>>);

fn module_shape(wasm: &[u8]) -> Shape {
    use wasmparser::{Operator, Parser, Payload};
    let (mut imports, mut defined) = (0, 0);
    let mut exports = Vec::new();
    let mut calls = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.unwrap() {
            Payload::ImportSection(s) => imports = s.count(),
            Payload::FunctionSection(s) => defined = s.count(),
            Payload::ExportSection(s) => {
                for e in s {
                    let e = e.unwrap();
                    exports.push((e.name.to_owned(), e.index));
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut targets = Vec::new();
                for op in body.get_operators_reader().unwrap() {
                    if let Operator::Call { function_index } = op.unwrap() {
                        targets.push(function_index);
                    }
                }
                calls.push(targets);
            }
            _ => {}
        }
    }
    (imports, defined, exports, calls)
}

#[test]
fn aot_module_validates() {
    for m in aot_samples() {
        wasmparser::validate(&m.wasm).unwrap_or_else(|e| panic!("{}: {e}", m.name));
        wasmparser::validate(&m.wasm_aot).unwrap_or_else(|e| panic!("{} aot: {e}", m.name));
    }
}

#[test]
fn aot_module_calls_imports_only_in_wrappers() {
    for m in aot_samples() {
        let (imports, defined, exports, calls) = module_shape(&m.wasm);
        let (a_imports, a_defined, a_exports, a_calls) = module_shape(&m.wasm_aot);
        assert_eq!(imports, a_imports, "{}", m.name);
        assert_eq!(a_defined, defined + imports, "{}", m.name);
        assert_eq!(exports, a_exports, "{}", m.name);
        let plain = defined as usize;
        // The original functions call no import in the AOT variant.
        for body in &a_calls[..plain] {
            assert!(body.iter().all(|&t| t >= imports), "{}: {body:?}", m.name);
        }
        // Every wrapper calls exactly its own import.
        for (k, body) in a_calls[plain..].iter().enumerate() {
            assert_eq!(body, &vec![k as u32], "{}", m.name);
        }
        // The plain variant still calls imports directly.
        assert!(calls.iter().flatten().any(|&t| t < imports), "{}", m.name);
        assert_eq!(mem_section(&m.wasm), mem_section(&m.wasm_aot), "{}", m.name);
    }
}

/// The AOT variant of a small sheet as a WAT snapshot (see `module_with_a_loop_spends_fuel`).
#[test]
fn aot_module_snapshot() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let program = Program::build(&project, &lib).unwrap();
    let text = wasmprinter::print_bytes(&program.wasm_module(1).unwrap().wasm_aot).unwrap();
    let path = repo_path("crates/crab-codegen/tests/snapshots/background.aot.wat");
    let expected = std::fs::read_to_string(&path)
        .ok()
        .map(|s| s.replace("\r\n", "\n"));
    if expected.as_deref() == Some(text.as_str()) {
        return;
    }
    if expected.is_none() || std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &text).unwrap();
        eprintln!("снимок записан: {}", path.display());
        return;
    }
    panic!("модуль отличается от снимка {}", path.display());
}

/// Panics when the module has an `f64` type, global, local or instruction (any operator whose
/// name mentions `F64`, conversions included).
fn assert_no_f64(wasm: &[u8], what: &str) {
    use wasmparser::{Parser, Payload, ValType};
    let f64_ty = |t: &ValType| *t == ValType::F64;
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.unwrap() {
            Payload::TypeSection(s) => {
                for rec in s {
                    for ty in rec.unwrap().types() {
                        if let wasmparser::CompositeInnerType::Func(f) = &ty.composite_type.inner {
                            assert!(
                                !f.params().iter().chain(f.results()).any(f64_ty),
                                "{what}: f64 in a function type"
                            );
                        }
                    }
                }
            }
            Payload::GlobalSection(s) => {
                for g in s {
                    assert!(!f64_ty(&g.unwrap().ty.content_type), "{what}: f64 global");
                }
            }
            Payload::CodeSectionEntry(body) => {
                for local in body.get_locals_reader().unwrap() {
                    assert!(!f64_ty(&local.unwrap().1), "{what}: f64 local");
                }
                for op in body.get_operators_reader().unwrap() {
                    let op = format!("{:?}", op.unwrap());
                    assert!(!op.contains("F64"), "{what}: {op}");
                }
            }
            _ => {}
        }
    }
}

/// `specs/no-f64`: the sheet modules of the examples have no `f64` types and no `f64`
/// instructions (the boards emulate them in software). Drivers (oled, lcd, sensors) are pasted
/// into the module, so they are checked too. Nothing is skipped: an example that cannot be
/// built is a failure.
#[test]
fn example_modules_have_no_f64() {
    let base = library();
    let session = std::env::temp_dir().join(format!("crab_nof64_{}", std::process::id()));
    let mut checked = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut dirs: Vec<_> = std::fs::read_dir(repo_path("examples"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        // Folders that are not projects (sources of example blocks).
        if !dir.join("logic.toml").exists() {
            continue;
        }
        let Ok(project) = Project::load(&dir) else {
            skipped.push(format!("{name} (not loadable)"));
            continue;
        };
        // The example's own blocks and boards, for this example only.
        let mut lib = base.clone();
        crab_core::packed::add_project_blocks(&dir, &session, &mut lib);
        let boards = dir.join(crab_core::packed::PACKED_BOARDS);
        if boards.is_dir() {
            let (b, _) = crab_core::boards::Boards::load(&boards);
            lib.set_boards(b);
        }
        let Ok(program) = Program::build(&project, &lib) else {
            skipped.push(format!("{name} (does not build)"));
            continue;
        };
        for sheet in program.sheets() {
            let Ok(built) = program.wasm_module(sheet) else {
                skipped.push(format!("{name}/{sheet} (no wasm module)"));
                continue;
            };
            assert_no_f64(&built.wasm, &format!("{name}/{sheet}"));
            checked.push(format!("{name}/{sheet}"));
        }
    }
    let _ = std::fs::remove_dir_all(&session);
    println!(
        "checked: {checked:?}
skipped: {skipped:?}"
    );
    assert!(checked.len() >= 10, "{checked:?}");
    assert!(skipped.is_empty(), "{skipped:?}");
}

/// The `block.wasm` of every library block (drivers) has no `f64` itself.
#[test]
fn library_block_wasm_has_no_f64() {
    let mut seen = 0;
    for entry in std::fs::read_dir(repo_path("library")).unwrap().flatten() {
        let path = entry.path().join("block.wasm");
        if let Ok(bytes) = std::fs::read(&path) {
            assert_no_f64(&bytes, &path.display().to_string());
            seen += 1;
        }
    }
    assert!(seen >= 4, "block.wasm found: {seen}");
}

/// A block with `f64` (the old interface, a computation or a bare local) is refused, with the
/// hint to rebuild it.
#[test]
fn a_block_with_f64_is_refused() {
    let lib_dir = std::env::temp_dir().join(format!("crab_f64_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&lib_dir);
    let cases = [
        (
            "old_io",
            r#"(module (import "crab" "input" (func (param i32) (result f64)))
                 (func (export "step") (param i32)))"#,
        ),
        (
            "math",
            r#"(module (func (export "step") (param i32)
                 (drop (f64.sqrt (f64.const 2)))))"#,
        ),
        (
            "local",
            r#"(module (func (export "step") (param i32) (local f64)))"#,
        ),
    ];
    for (kind, wat) in cases {
        let dir = lib_dir.join(kind);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("block.toml"),
            format!(
                "[block]
type = \"{kind}\"
name = \"{kind}\"
group = \"T\"
description = \"t\"

[[output]]
name = \"out\"
type = \"int\"
"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("block.wasm"), wat::parse_str(wat).unwrap()).unwrap();
        let check = crab_codegen::check_block(&dir, &library());
        assert!(
            check
                .diags
                .iter()
                .any(|d| d.code == "wasm-f64" && d.message.contains("пересоберите блок")),
            "{kind}: {:?}",
            check.diags
        );
    }
    let _ = std::fs::remove_dir_all(&lib_dir);
}

/// `period_ms` of the project goes into `module.toml` and into the `period_ms` export, always.
#[test]
fn module_carries_the_cycle_period() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert!(
        built.manifest.contains("period_ms = 10\n"),
        "{}",
        built.manifest
    );
    project.config.run.period_ms = 2;
    let built = Program::build(&project, &lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    assert!(
        built.manifest.contains("period_ms = 2\n"),
        "{}",
        built.manifest
    );
    let text = wasmprinter::print_bytes(&built.wasm).unwrap();
    assert!(text.contains("(export \"period_ms\""), "{text}");
    assert!(text.contains("i32.const 2"), "{text}");
}

/// Groups of one sheet change nothing: the module of every sheet is byte for byte the same as
/// without groups (the snapshots of the sheets above keep holding for the same reason).
#[test]
fn one_sheet_groups_build_the_same_module() {
    let lib = library();
    for name in ["background", "text_wasm", "mqtt_wasm", "selftest_logic2"] {
        let project = Project::load(repo_path(&format!("examples/{name}"))).unwrap();
        let plain = Program::build(&project, &lib).unwrap();
        let mut grouped = Program::build(&project, &lib).unwrap();
        let singles: Vec<Vec<u32>> = plain.sheets().into_iter().map(|s| vec![s]).collect();
        grouped.set_groups(singles).unwrap();
        assert_eq!(plain.sheets(), grouped.sheets(), "{name}");
        assert_eq!(plain.tag_table(), grouped.tag_table(), "{name}");
        for sheet in plain.sheets() {
            let (a, b) = (plain.wasm_module(sheet), grouped.wasm_module(sheet));
            match (a, b) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a.wasm, b.wasm, "{name} sheet {sheet}");
                    assert_eq!(a.wasm_aot, b.wasm_aot, "{name} sheet {sheet}");
                    assert_eq!(a.manifest, b.manifest, "{name} sheet {sheet}");
                }
                (a, b) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "{name} sheet {sheet}"),
            }
            assert_eq!(grouped.sheet_module(sheet).unwrap().sheets, vec![sheet]);
        }
    }
}

/// Two sheets in one group are one module: the border between them is gone, so no value of
/// theirs crosses it as a tag, and the blocks of both run in the order of the program.
#[test]
fn a_group_of_two_sheets_is_one_module_without_the_border() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let mut program = Program::build(&project, &lib).unwrap();
    assert!(!program.tag_table().is_empty());
    let separate: usize = [1, 2]
        .iter()
        .map(|&s| program.sheet_module(s).unwrap().blocks.len())
        .sum();

    program.set_groups(vec![vec![2, 1]]).unwrap();
    assert_eq!(program.groups, vec![vec![1, 2]]);
    assert_eq!(program.sheets(), vec![1]);
    assert_eq!(program.physical_sheets(), vec![1, 2]);
    assert!(program.tag_table().is_empty());

    let module = program.sheet_module(1).unwrap();
    assert_eq!(module.sheets, vec![1, 2]);
    assert_eq!(module.blocks.len(), separate);
    assert!(module.tags.is_empty());
    assert!(module.blocks.windows(2).all(|w| w[0] < w[1]));
    // The variable written on one sheet and read on the other is a local of the module now.
    assert_eq!(module.locals.len(), 1);

    let wasm = program.wasm_module(1).unwrap();
    wasmparser::validate(&wasm.wasm).unwrap();
    // A member of the group is not a module of its own.
    assert_eq!(program.sheet_module(2).unwrap_err(), SheetError::Empty(2));
}

/// The rule between joined sheets: blocks run in the order of the program (data flow over all
/// sheets), so a value written on one sheet is read on the other in the same step. Over the
/// border of two modules the reader sees the value of the writer's last step when its module
/// runs first, so joining never makes a link slower.
#[test]
fn joined_sheets_see_each_other_in_the_same_step() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let mut program = Program::build(&project, &lib).unwrap();
    program.set_groups(vec![vec![1, 2]]).unwrap();
    // Position of each block in the module and the signal that block writes.
    let module = program.sheet_module(1).unwrap();
    let mut crossing = 0;
    for (at, &bi) in module.blocks.iter().enumerate() {
        let inst = &program.blocks[bi];
        for input in inst.inputs.values() {
            let crab_codegen::Source::Signal { index, .. } = input.source else {
                continue;
            };
            let writer = module
                .blocks
                .iter()
                .position(|&b| program.blocks[b].outputs.values().any(|&s| s == index))
                .expect("the writer is in the module");
            assert!(writer < at, "{} reads a later block", inst.block.id);
            let sheet_of = |id: &str| project.layout.blocks.get(id).map_or(1, |p| p.sheet);
            if sheet_of(&program.blocks[module.blocks[writer]].block.id) != sheet_of(&inst.block.id)
            {
                crossing += 1;
            }
        }
    }
    assert!(crossing > 0, "the example has no link between the sheets");
}

#[test]
fn bad_groups_are_refused_and_change_nothing() {
    let lib = library();
    let project = background();
    let mut program = Program::build(&project, &lib).unwrap();
    assert_eq!(program.set_groups(vec![vec![]]), Err(GroupError::Empty));
    assert_eq!(
        program.set_groups(vec![vec![1, 9]]),
        Err(GroupError::NoSuchSheet(9))
    );
    assert_eq!(
        program.set_groups(vec![vec![1], vec![1, 2]]),
        Err(GroupError::InTwoGroups(1))
    );
    assert!(program.groups.is_empty());
    assert_eq!(program.sheets(), vec![1, 2]);
}

/// Every example project: the plan is valid, keeps every sheet in exactly one module, and a
/// module made of sheets that built alone builds joined and is valid WASM.
#[test]
fn auto_groups_of_the_examples_build() {
    let lib = library();
    let dir = repo_path("examples");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let Ok(project) = Project::load(&path) else {
            continue;
        };
        let Ok(plain) = Program::build(&project, &lib) else {
            continue;
        };
        let mut program = Program::build(&project, &lib).unwrap();
        program.auto_group(None).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Every sheet is in one module.
        let mut covered: Vec<u32> = program
            .sheets()
            .into_iter()
            .flat_map(|unit| program.sheets_of_module(unit))
            .collect();
        covered.sort_unstable();
        assert_eq!(covered, plain.physical_sheets(), "{name}");
        for group in &program.groups {
            let alone_ok = group.iter().all(|&s| plain.wasm_module(s).is_ok());
            let joined = program.wasm_module(group[0]);
            if alone_ok {
                let wasm = joined.unwrap_or_else(|e| panic!("{name} {group:?}: {e:?}"));
                wasmparser::validate(&wasm.wasm).unwrap();
            }
        }
    }
}

/// Two sheets of one class are joined by the plan, two of different classes are not.
#[test]
fn auto_group_joins_sheets_of_one_class_only() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    // As the example is, sheet 2 is a background sheet: no group.
    let mut program = Program::build(&project, &lib).unwrap();
    assert!(program.plan_groups(None).is_empty());
    program.auto_group(None).unwrap();
    assert_eq!(program.sheets(), vec![1, 2]);

    // Both normal: one module, and it builds.
    for info in &mut project.layout.sheets {
        info.background = false;
    }
    let mut program = Program::build(&project, &lib).unwrap();
    assert_eq!(program.plan_groups(None), vec![vec![1, 2]]);
    program.auto_group(None).unwrap();
    assert_eq!(program.sheets(), vec![1]);
    wasmparser::validate(&program.wasm_module(1).unwrap().wasm).unwrap();

    // The board's variant joins them as well, in debug mode too, and the module builds.
    for watch in [false, true] {
        let mut program = Program::build(&project, &lib).unwrap();
        program.auto_group_for_board(watch).unwrap();
        assert_eq!(program.sheets(), vec![1], "watch {watch}");
        wasmparser::validate(&program.wasm_module_with(1, watch).unwrap().wasm).unwrap();
    }

    // One of them fast: they stay apart.
    project.logic.sheets.push(crab_core::SheetExecution {
        number: 2,
        speed: crab_core::SheetSpeed::Fast,
    });
    let program = Program::build(&project, &lib).unwrap();
    assert!(program.plan_groups(None).is_empty());
}

/// What the `outputs()` export of a module returns, read from its text form.
fn outputs_export(wasm: &[u8]) -> i32 {
    let text = wasmprinter::print_bytes(wasm).unwrap();
    let export = text
        .lines()
        .find(|l| l.contains("(export \"outputs\""))
        .expect("no outputs export");
    let index: String = export
        .split("(func ")
        .nth(1)
        .unwrap()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let head = format!("(func (;{index};)");
    let mut lines = text.lines().skip_while(|l| !l.contains(&head));
    lines.next().unwrap();
    let body = lines.next().unwrap().trim();
    body.strip_prefix("i32.const ").unwrap().parse().unwrap()
}

/// The module says how many output slots the host must keep: none without `watch`, one per
/// watched signal with it (the master then holds no more values than that).
#[test]
fn module_tells_how_many_outputs_it_reports() {
    let lib = library();
    let mut project = background();
    project.logic.vars[0].retain = false;
    let program = Program::build(&project, &lib).unwrap();
    let plain = program.wasm_module_with(1, false).unwrap();
    assert_eq!(outputs_export(&plain.wasm), 0);
    let watched = program.wasm_module_with(1, true).unwrap();
    assert!(!watched.watched.is_empty());
    assert_eq!(outputs_export(&watched.wasm), watched.watched.len() as i32);
}
