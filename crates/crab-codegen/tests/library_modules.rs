//! Every block of the library and every example goes to a sheet module (table-driven).
//! This is the coverage that replaced the old sketch snapshots: a block that the module
//! generator refuses fails here by name.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crab_codegen::{GenError, Program};
use crab_core::{Library, Project, Severity};

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn library() -> Library {
    let (lib, errors) = Library::load(repo("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    lib
}

/// Builds every sheet of the project as a module; the error text of the first failure.
fn modules(project: &Project, lib: &Library) -> Result<usize, String> {
    let project = crab_codegen::prepare(project, lib);
    let program = match Program::build(&project, lib) {
        Ok(p) => p,
        Err(GenError::Schema(diags)) => {
            let first = diags
                .iter()
                .find(|d| d.severity == Severity::Error)
                .map_or_else(|| "schema error".to_owned(), |d| d.message.clone());
            return Err(first);
        }
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = 0;
    for sheet in program.sheets() {
        let module = program.wasm_module(sheet).map_err(|e| e.to_string())?;
        assert!(!module.wasm.is_empty());
        bytes += module.wasm.len();
    }
    Ok(bytes)
}

#[test]
fn every_library_block_builds_a_module() {
    let lib = library();
    let root = std::env::temp_dir().join(format!("crab_lib_modules_{}", std::process::id()));
    // Screen widgets, menu items and the menu only exist next to a display, the LoRa modem needs
    // pins and partner blocks: alone they fail the schema check by design; `examples/display_menu`
    // and `tests/lora_config.rs` (both ends build into modules) cover them.
    let mut blocks: Vec<_> = lib
        .iter()
        .filter(|b| {
            let kind = b.def.info.kind.as_str();
            !crab_core::project::is_screen_kind(kind)
                && kind != "menu"
                && !matches!(kind, "lora_e220" | "lora_point" | "lora_centre")
                // A Modbus tag or device needs its master and owner: `modbus_tags_and_devices_build_modules`.
                && !matches!(kind, "modbus_tag" | "modbus_device")
                && !crab_core::project::ZIGBEE_KINDS.contains(&kind)
        })
        .collect();
    blocks.sort_by(|a, b| a.def.info.kind.cmp(&b.def.info.kind));
    assert!(blocks.len() > 100, "the library looks empty");
    let mut bad = Vec::new();
    for block in blocks {
        let kind = &block.def.info.kind;
        let result = crab_codegen::block_check::one_block_project(&root, &block.def)
            .map_err(|e| e.to_string())
            .and_then(|dir| Project::load(&dir).map_err(|e| e.to_string()))
            .and_then(|project| modules(&project, &lib));
        if let Err(e) = result {
            bad.push(format!("{kind}: {e}"));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn zigbee_blocks_build_for_c6_and_require_explicit_master_capability() {
    let lib = library();
    let root = std::env::temp_dir().join(format!("crab_zigbee_modules_{}", std::process::id()));
    let b = &lib.get("zigbee_join").unwrap().def;
    let dir = crab_codegen::block_check::one_block_project(&root, b).unwrap();
    let mut project = Project::load(&dir).unwrap();
    let block: crab_core::Block =
        toml::from_str("id = \"onoff\"\ntype = \"zigbee_on_off\"").unwrap();
    project.logic.blocks.push(block);
    assert!(modules(&project, &lib).is_err());
    project.config.board.fqbn = "esp32:esp32:esp32c6".into();
    project.config.uart.clear();
    let prepared = crab_codegen::prepare(&project, &lib);
    let program = Program::build(&prepared, &lib).unwrap();
    let module = program.wasm_module_with(1, true).unwrap();
    assert!(module.needs.iter().any(|n| n == "zigbee"));
    wasmparser::validate(&module.wasm).unwrap();
}

/// The page draws widgets in the order of the layout, so a later one lies on top: the module hands
/// the layout sorted by `layer` (a shape lies under the rest by default, equal layers keep the
/// order of the project).
#[test]
fn linked_web_switch_builds_a_valid_module() {
    let lib = library();
    let mut project = Project::load(repo("examples/web_wasm")).unwrap();
    project.logic.links.push(crab_core::Link {
        from: crab_core::PortRef::new("btn", "out"),
        to: crab_core::PortRef::new("sw", "in"),
    });
    let project = crab_codegen::prepare(&project, &lib);
    let program = Program::build(&project, &lib).unwrap();
    for sheet in program.sheets() {
        wasmparser::validate(&program.wasm_module(sheet).unwrap().wasm).unwrap();
    }
}

#[test]
fn web_select_exports_options() {
    let lib = library();
    let mut project = Project::load(repo("examples/web_wasm")).unwrap();
    project.logic.blocks.push(crab_core::Block {
        id: "mode".into(),
        kind: "web_select".into(),
        params: [(
            "options".into(),
            crab_core::ParamValue::Text("0=Off; 1=On".into()),
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    });
    let project = crab_codegen::prepare(&project, &lib);
    let program = Program::build(&project, &lib).unwrap();
    assert!(program.sheets().into_iter().any(|s| {
        let wasm = program.wasm_module(s).unwrap().wasm;
        wasmparser::validate(&wasm).unwrap();
        let needle = br#""options":"0=Off; 1=On""#;
        wasm.windows(needle.len()).any(|w| w == needle)
    }));
}

#[test]
fn linked_web_button_and_text_input_build_valid_modules() {
    let lib = library();
    let mut project = Project::load(repo("examples/web_wasm")).unwrap();
    project.logic.blocks.push(crab_core::Block {
        id: "tin".into(),
        kind: "web_text_input".into(),
        ..Default::default()
    });
    project.logic.blocks.push(crab_core::Block {
        id: "txt_src".into(),
        kind: "text_const".into(),
        params: [("value".into(), crab_core::ParamValue::Text("hello".into()))]
            .into_iter()
            .collect(),
        ..Default::default()
    });
    project.logic.links.push(crab_core::Link {
        from: crab_core::PortRef::new("sw", "out"),
        to: crab_core::PortRef::new("btn", "in"),
    });
    project.logic.links.push(crab_core::Link {
        from: crab_core::PortRef::new("txt_src", "out"),
        to: crab_core::PortRef::new("tin", "in"),
    });
    let project = crab_codegen::prepare(&project, &lib);
    let program = Program::build(&project, &lib).unwrap();
    let mut saw_text_source = false;
    for s in program.sheets() {
        let normal = program.wasm_module(s).unwrap();
        let watched = program.wasm_module_with(s, true).unwrap();
        wasmparser::validate(&normal.wasm).unwrap();
        wasmparser::validate(&watched.wasm).unwrap();
        assert!(normal.watched_texts.is_empty());
        saw_text_source |= watched.watched_texts.iter().any(|key| key == "txt_src.out");
    }
    assert!(saw_text_source);
}

#[test]
fn web_layout_follows_the_layers() {
    let lib = library();
    let mut project = Project::load(repo("examples/web_wasm")).unwrap();
    let head = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "head")
        .unwrap();
    head.params
        .insert("layer".into(), crab_core::ParamValue::Int(5));
    let project = crab_codegen::prepare(&project, &lib);
    let program = Program::build(&project, &lib).unwrap();
    let wasm: Vec<u8> = program
        .sheets()
        .into_iter()
        .flat_map(|s| program.wasm_module(s).unwrap().wasm)
        .collect();
    let at = |caption: &str| {
        let needle = format!("\"l\":\"{caption}\"");
        wasm.windows(needle.len())
            .position(|w| w == needle.as_bytes())
            .unwrap_or_else(|| panic!("{caption} is not in the layout"))
    };
    // `line` (a shape, layer -1) has no caption: the shape goes before the first widget.
    let shape = {
        let needle = b"\"k\":\"shape\"";
        wasm.windows(needle.len())
            .position(|w| w == needle)
            .unwrap()
    };
    assert!(shape < at("Светодиод"), "the shape lies under the rest");
    assert!(at("Светодиод") < at("Шкала"), "equal layers keep the order");
    assert!(at("Шкала") < at("Управление"), "layer 5 is on top");
}

/// Alignment (`j`) and tiles (`tl`) go into the layout only when set, to keep it short.
#[test]
fn web_layout_carries_alignment_and_tiles() {
    let lib = library();
    let layout = |set: bool| {
        let mut project = Project::load(repo("examples/web_wasm")).unwrap();
        if set {
            for (id, name, value) in [
                ("shown", "align", crab_core::ParamValue::Int(2)),
                ("page", "tiles", crab_core::ParamValue::Bool(true)),
            ] {
                let b = project
                    .logic
                    .blocks
                    .iter_mut()
                    .find(|b| b.id == id)
                    .unwrap();
                b.params.insert(name.into(), value);
            }
        }
        let project = crab_codegen::prepare(&project, &lib);
        let program = Program::build(&project, &lib).unwrap();
        let wasm: Vec<u8> = program
            .sheets()
            .into_iter()
            .flat_map(|s| program.wasm_module(s).unwrap().wasm)
            .collect();
        String::from_utf8_lossy(&wasm).into_owned()
    };
    let plain = layout(false);
    assert!(!plain.contains("\"j\":") && !plain.contains("\"tl\":"));
    let set = layout(true);
    assert!(set.contains("\"j\":2}"), "the value is aligned right");
    assert!(set.contains("\"tl\":1"), "tiles are on");
}

/// Colours go into page styles and SVG attributes: markup or `url()` in them is refused.
#[test]
fn web_colours_are_validated() {
    let lib = library();
    let build = |param: &str, value: &str| {
        let mut project = Project::load(repo("examples/web_wasm")).unwrap();
        let (block, name) = if param == "bg" {
            ("page", "bg")
        } else {
            ("line", param)
        };
        project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == block)
            .unwrap()
            .params
            .insert(name.into(), crab_core::ParamValue::Text(value.into()));
        modules(&project, &lib)
    };
    for good in ["#ff0000", "rgb(1,2,3)", "red", ""] {
        for p in ["color", "back", "bg"] {
            build(p, good).unwrap_or_else(|e| panic!("{p}={good}: {e}"));
        }
    }
    for bad in [
        "x\"/><img src=x onerror=alert(1)>",
        "red;background:url(//e)",
        "url(x)",
    ] {
        for p in ["color", "back", "bg"] {
            let e = build(p, bad).expect_err(bad);
            assert!(e.contains("недопустимый цвет"), "{p}={bad}: {e}");
        }
    }
}

/// The «Система» page carries the network form when the page has a password, the board Wi-Fi and
/// no form widget; without the password the form is left out.
#[test]
fn system_page_gets_the_network_form() {
    let lib = library();
    let layout_of = |password: &str| {
        let mut project = Project::load(repo("examples/web_wasm")).unwrap();
        project.logic.blocks.retain(|b| b.kind != "web_net");
        let ids: Vec<String> = project.logic.blocks.iter().map(|b| b.id.clone()).collect();
        project
            .logic
            .links
            .retain(|l| ids.contains(&l.from.block) && ids.contains(&l.to.block));
        let page = project
            .logic
            .blocks
            .iter_mut()
            .find(|b| b.id == "page")
            .unwrap();
        page.params.insert(
            "password".into(),
            crab_core::ParamValue::Text(password.into()),
        );
        let project = crab_codegen::prepare(&project, &lib);
        let program = Program::build(&project, &lib).unwrap();
        let wasm: Vec<u8> = program
            .sheets()
            .into_iter()
            .flat_map(|s| program.wasm_module(s).unwrap().wasm)
            .collect();
        let needle = r#"{"k":"net","l":"Сеть""#.as_bytes();
        wasm.windows(needle.len()).any(|w| w == needle)
    };
    assert!(layout_of("1234"), "the form is on the «Система» page");
    assert!(!layout_of(""), "no form without the page password");
}

/// Board of the Modbus test: UART1 for the slave role, UART2 for the master.
const MODBUS_BOARD: &str =
    "[project]\nname = \"modbus\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n\n\
    [[uart]]\nnumber = 1\nspeed = 19200\nformat = \"8N1\"\nrx = 25\ntx = 27\n\n\
    [[uart]]\nnumber = 2\nspeed = 9600\nformat = \"8N1\"\nrx = 16\ntx = 17\n";

/// `modbus_device` and `modbus_tag` in one project: a master with two devices, a tag of each
/// device read (output connected) and written (input connected), and the slave role of the board
/// with a read and a write tag.
#[test]
fn modbus_tags_and_devices_build_modules() {
    let lib = library();
    let logic = r#"
[[block]]
id = "master"
type = "modbus_rtu_master"
uart = 2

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
"#;
    let mut project = Project::from_sources("modbus", MODBUS_BOARD, logic, "").unwrap();
    assert_eq!(
        project.config.run.modbus_enabled, None,
        "older projects keep their behavior"
    );
    let uses_modbus = |project: &Project| {
        let project = crab_codegen::prepare(project, &lib);
        let program = Program::build(&project, &lib).unwrap();
        program.sheets().into_iter().any(|sheet| {
            let module = program.wasm_module(sheet).unwrap();
            module.needs.iter().any(|need| need == "modbus")
                || module.wasm.windows(7).any(|word| word == b"\x06modbus")
        })
    };
    assert!(uses_modbus(&project));
    project.config.run.modbus_enabled = Some(false);
    assert!(!uses_modbus(&project));
}

#[test]
fn every_example_builds_modules() {
    let lib = library();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo("examples"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|d| d.join("project.toml").is_file())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    let session = std::env::temp_dir().join(format!("crab_ex_blocks_{}", std::process::id()));
    let mut bad = Vec::new();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let project = match Project::load(&dir) {
            Ok(p) => p,
            Err(e) => {
                bad.push(format!("{name}: {e}"));
                continue;
            }
        };
        // The example's own blocks and boards, for this example only.
        let mut lib = lib.clone();
        crab_core::packed::add_project_blocks(&dir, &session, &mut lib);
        let boards = dir.join(crab_core::packed::PACKED_BOARDS);
        if boards.is_dir() {
            let (b, _) = crab_core::boards::Boards::load(&boards);
            lib.set_boards(b);
        }
        if let Err(e) = modules(&project, &lib) {
            bad.push(format!("{name}: {e}"));
        }
    }
    let _ = std::fs::remove_dir_all(&session);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Every library block must be covered by an example, and thus by `every_example_builds_modules`.
#[test]
fn every_block_has_an_example() {
    let lib = library();
    let used: BTreeSet<String> = std::fs::read_dir(repo("examples"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|d| d.join("project.toml").is_file())
        .flat_map(|dir| Project::load(&dir).unwrap().logic.blocks)
        .map(|b| b.kind)
        .collect();
    let missing: Vec<&str> = lib
        .iter()
        .map(|b| b.def.info.kind.as_str())
        .filter(|kind| !used.contains(*kind))
        .collect();
    assert!(
        missing.is_empty(),
        "блоки без примера в examples/: {missing:?}"
    );
}

#[test]
fn schema_errors_stop_generation() {
    let mut project = Project::load(repo("examples/pump")).unwrap();
    project.logic.links.pop();
    let error = modules(&project, &library()).unwrap_err();
    assert!(error.contains("pump"), "{error}");
}

/// The counter in the `sawtooth` and `triangle` modes (its min and max) builds a module; the
/// numbers are checked against the simulation in `crab-sim/tests/wasm_emit.rs`.
#[test]
fn counter_shapes_build_modules() {
    let lib = library();
    let project = Project::load(repo("crates/crab-sim/tests/fixtures/wasm_counter_modes")).unwrap();
    modules(&project, &lib).unwrap();
}
