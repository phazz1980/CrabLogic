//! The command set against an in-memory project.

use std::fs;
use std::path::PathBuf;

use crab_ai::{call, tools, Context};
use crab_core::{Library, ParamValue, Project};
use serde_json::{json, Value};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

struct Mem {
    project: Project,
    lib: Library,
    lib_dir: PathBuf,
    edits: usize,
}

impl Context for Mem {
    fn project(&self) -> &Project {
        &self.project
    }

    fn library(&self) -> &Library {
        &self.lib
    }

    fn library_dir(&self) -> PathBuf {
        self.lib_dir.clone()
    }

    fn edit(
        &mut self,
        edit: &mut dyn FnMut(&mut Project) -> Result<(), String>,
    ) -> Result<(), String> {
        // All or nothing, as in the real contexts.
        let mut p = self.project.clone();
        edit(&mut p)?;
        self.project = p;
        self.edits += 1;
        Ok(())
    }

    fn upload_modules(&mut self, _: Option<String>, _: bool) -> Result<String, String> {
        Err("заливка в тестах не нужна".into())
    }

    fn live_values(&mut self) -> Result<Vec<(String, String, bool)>, String> {
        Ok(vec![("button.out".into(), "1".into(), false)])
    }

    fn reload_library(&mut self) -> Result<(), String> {
        let mut lib = Library::load(repo_path("library")).unwrap().0;
        lib.add_user_dir(&self.lib_dir).map_err(|e| e.to_string())?;
        self.lib = lib;
        Ok(())
    }
}

fn ctx(name: &str) -> Mem {
    let project = Project::load(repo_path("examples/button")).unwrap();
    let lib_dir = repo_path("target/test-ai-lib").join(name);
    let _ = fs::remove_dir_all(&lib_dir);
    fs::create_dir_all(&lib_dir).unwrap();
    Mem {
        project,
        lib: Library::load(repo_path("library")).unwrap().0,
        lib_dir,
        edits: 0,
    }
}

fn run(c: &mut Mem, name: &str, args: Value) -> Result<Value, String> {
    call(c, name, &args)
}

#[test]
fn every_tool_has_an_object_schema() {
    for t in tools() {
        assert_eq!(t.input_schema["type"], "object", "{}", t.name);
        assert!(!t.description.is_empty());
    }
}

#[test]
fn builds_a_schema_step_by_step() {
    let mut c = ctx("steps");
    let r = run(
        &mut c,
        "add_block",
        json!({"type": "timer_on", "id": "delay", "params": {"time": "2s"}}),
    )
    .unwrap();
    assert_eq!(r["id"], "delay");
    // The new timer's input is not connected yet: the check says so.
    assert!(r["check"]["errors"].to_string().contains("delay"));
    assert_eq!(r["check"]["errors"][0]["kind"], "input-empty");

    run(
        &mut c,
        "connect",
        json!({"from": "button.out", "to": "delay.in"}),
    )
    .unwrap();
    let r = run(
        &mut c,
        "connect",
        json!({"from": "delay.out", "to": "led.in"}),
    )
    .unwrap();
    assert_eq!(r["check"]["errors"], json!([]));
    assert_eq!(r["check"]["order"], json!(["button", "delay", "led"]));

    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    let blocks = schema["logic"]["block"].as_array().unwrap();
    assert_eq!(blocks.len(), 3);
    assert_eq!(schema["placement"]["delay"]["sheet"], 1);

    let r = run(&mut c, "build", json!({})).unwrap();
    let modules = r["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0]["sheet"], 1);
    assert!(modules[0]["wasm_bytes"].as_u64().unwrap() > 0);
}

/// A batch is one edit (one undo step in the editor); if one command fails, nothing changes.
#[test]
fn a_batch_is_one_edit_or_nothing() {
    let mut c = ctx("batch");
    let r = run(
        &mut c,
        "batch",
        json!({"commands": [
            {"name": "add_block", "args": {"type": "timer_on", "id": "t1"}},
            {"name": "add_block", "args": {"type": "timer_on", "id": "t2", "params": {"time": "3s"}}},
            {"name": "connect", "args": {"from": "t1.out", "to": "t2.in"}},
        ]}),
    )
    .unwrap();
    assert_eq!(r["results"][1]["id"], "t2");
    assert_eq!(c.edits, 1);
    assert!(c.project.logic.blocks.iter().any(|b| b.id == "t2"));

    let before = c.project.clone();
    let err = run(
        &mut c,
        "batch",
        json!({"commands": [
            {"name": "remove_block", "args": {"id": "t1"}},
            {"name": "remove_block", "args": {"id": "no_such_block"}},
        ]}),
    )
    .unwrap_err();
    assert!(err.contains("команда 2"), "{err}");
    assert_eq!(c.edits, 1);
    assert!(c.project == before, "a failed batch changes nothing");

    // A command that writes files is refused before anything runs.
    let err = run(
        &mut c,
        "batch",
        json!({"commands": [
            {"name": "remove_block", "args": {"id": "t1"}},
            {"name": "create_block_type", "args": {"type": "x", "block_toml": "", "wasm_base64": ""}},
        ]}),
    )
    .unwrap_err();
    assert!(err.contains("команда 2 «create_block_type»"), "{err}");
    assert_eq!(c.edits, 1);
    assert!(c.project == before);
}

#[test]
fn failed_edits_change_nothing() {
    let mut c = ctx("failed");
    let before = c.project.logic.clone();
    let err = run(
        &mut c,
        "add_block",
        json!({"type": "timer_on", "params": {"time": "скоро"}}),
    )
    .unwrap_err();
    assert!(err.contains("time"), "{err}");
    assert!(run(
        &mut c,
        "connect",
        json!({"from": "led.in", "to": "button.out"})
    )
    .is_err());
    assert!(run(&mut c, "connect", json!({"from": "nope", "to": "led.in"})).is_err());
    assert_eq!(c.project.logic, before);
    assert_eq!(c.edits, 0);
}

#[test]
fn constants_and_inversion() {
    let mut c = ctx("const");
    run(
        &mut c,
        "invert_port",
        json!({"port": "button.out", "output": true}),
    )
    .unwrap();
    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    assert!(schema["logic"].to_string().contains("\"invert\":[\"out\"]"));
    let r = run(&mut c, "build", json!({})).unwrap();
    assert!(!r["modules"].as_array().unwrap().is_empty());
    // Not an input of the button, and not a logical constant.
    assert!(run(
        &mut c,
        "invert_port",
        json!({"port": "button.out", "output": false})
    )
    .is_err());
    assert!(run(
        &mut c,
        "set_input_const",
        json!({"input": "led.in", "value": 1.5})
    )
    .is_err());

    // A constant replaces the link; removing it leaves the input unconnected.
    let r = run(
        &mut c,
        "set_input_const",
        json!({"input": "led.in", "value": true}),
    )
    .unwrap();
    assert_eq!(r["check"]["errors"], json!([]));
    assert!(c.project.logic.links.is_empty());
    let r = run(
        &mut c,
        "set_input_const",
        json!({"input": "led.in", "value": null}),
    )
    .unwrap();
    assert!(r["check"]["errors"].to_string().contains("led"));
}

#[test]
fn variables() {
    let mut c = ctx("vars");
    run(
        &mut c,
        "set_variable",
        json!({"name": "limit", "type": "float", "init": 22.5, "description": "уставка"}),
    )
    .unwrap();
    let r = run(
        &mut c,
        "add_variable_block",
        json!({"var": "limit", "write": false}),
    )
    .unwrap();
    assert_eq!(r["id"], "limit_r1");
    run(
        &mut c,
        "set_variable",
        json!({"name": "limit", "type": "float", "rename_to": "setpoint"}),
    )
    .unwrap();
    assert_eq!(
        c.project.logic.blocks.last().unwrap().var_name(),
        Some("setpoint")
    );
    run(&mut c, "remove_variable", json!({"name": "setpoint"})).unwrap();
    assert!(c.project.logic.vars.is_empty());
}

#[test]
fn expanders() {
    let mut c = ctx("expanders");
    run(
        &mut c,
        "set_expander",
        json!({"id": "relays", "chip": "pcf8575"}),
    )
    .unwrap();
    // an address of another chip is refused, and the project stays as it was
    let bad = run(
        &mut c,
        "set_expander",
        json!({"id": "relays", "address": 56}),
    );
    assert!(bad.unwrap_err().contains("0x38"));
    for id in ["lamp", "fan"] {
        run(
            &mut c,
            "add_block",
            json!({"type": "digital_out", "id": id}),
        )
        .unwrap();
    }
    run(
        &mut c,
        "place_on_expander",
        json!({"block": "lamp", "expander": "relays", "pin": 12}),
    )
    .unwrap();
    // the schema tells which pins are taken
    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    let e = &schema["expanders"][0];
    assert_eq!(e["id"], "relays");
    assert_eq!(e["pins"], 16);
    assert_eq!(e["taken"][0], json!({"pin": 12, "block": "lamp"}));
    // busy, out of range and still-used expander are refused
    let busy = run(
        &mut c,
        "place_on_expander",
        json!({"block": "fan", "expander": "relays", "pin": 12}),
    );
    assert!(busy.unwrap_err().contains("lamp"));
    let range = run(
        &mut c,
        "place_on_expander",
        json!({"block": "fan", "expander": "relays", "pin": 16}),
    );
    assert!(range.unwrap_err().contains("P15"));
    let used = run(&mut c, "remove_expander", json!({"id": "relays"}));
    assert!(used.unwrap_err().contains("lamp"));
    // a rename takes the blocks along; taking them off allows the removal
    run(
        &mut c,
        "set_expander",
        json!({"id": "relays", "rename_to": "lamps"}),
    )
    .unwrap();
    assert_eq!(
        c.project.logic.block("lamp").unwrap().expander.as_deref(),
        Some("lamps")
    );
    run(
        &mut c,
        "place_on_expander",
        json!({"block": "lamp", "expander": null}),
    )
    .unwrap();
    run(&mut c, "remove_expander", json!({"id": "lamps"})).unwrap();
    assert!(c.project.logic.expanders.is_empty());
}

#[test]
fn library_queries() {
    let mut c = ctx("lib");
    let found = run(&mut c, "list_block_types", json!({"filter": "таймер"})).unwrap();
    let kinds: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["type"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"timer_on"), "{kinds:?}");
    let t = run(&mut c, "get_block_type", json!({"type": "timer_on"})).unwrap();
    assert!(t["docs"].as_str().unwrap().contains("TON"));
    // Built-in blocks run from Rust code of the program: no module file of their own.
    assert_eq!(t["has_wasm"], false);
}

/// Standard base64 of `data` (the tool takes `block.wasm` as text).
fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
        out.extend(std::iter::repeat_n('=', 3 - chunk.len()));
    }
    out
}

#[test]
fn creates_block_types_only_when_valid() {
    let mut c = ctx("create");
    let example =
        repo_path("skills/crablogic-block/examples/window_check/project/library/window_check");
    let toml = fs::read_to_string(example.join("block.toml")).unwrap();
    let wasm = base64(&fs::read(example.join("block.wasm")).unwrap());

    // The type in block.toml must match the requested one.
    let bad = run(
        &mut c,
        "create_block_type",
        json!({"type": "twice", "block_toml": toml, "wasm_base64": wasm}),
    );
    assert!(bad.is_err());
    assert!(!c.lib_dir.join("twice").exists());

    // A block without a module (the old C++ way) is refused.
    let none = run(
        &mut c,
        "create_block_type",
        json!({"type": "window_check", "block_toml": toml, "wasm_base64": "", "template": "// @loop\n"}),
    );
    assert!(none.is_err());
    assert!(!c.lib_dir.join("window_check").exists());
    let junk = run(
        &mut c,
        "create_block_type",
        json!({"type": "window_check", "block_toml": toml, "wasm_base64": "это не base64"}),
    );
    assert!(junk.unwrap_err().contains("base64"));

    run(
        &mut c,
        "create_block_type",
        json!({"type": "window_check", "block_toml": toml, "wasm_base64": wasm,
               "docs": "# Окно\n"}),
    )
    .unwrap();
    assert!(c.lib.get("window_check").is_some() && c.lib.is_user("window_check"));
    let t = run(&mut c, "get_block_type", json!({"type": "window_check"})).unwrap();
    assert_eq!(t["has_wasm"], true);
    let builtin = "[block]
type = \"and\"
name = \"И\"
group = \"Логика\"
";
    let taken = run(
        &mut c,
        "create_block_type",
        json!({"type": "and", "block_toml": builtin, "wasm_base64": wasm}),
    );
    assert!(taken.unwrap_err().contains("встроенным"));
    let again = run(
        &mut c,
        "create_block_type",
        json!({"type": "window_check", "block_toml": toml, "wasm_base64": wasm}),
    );
    assert!(again.unwrap_err().contains("уже есть"));
}

#[test]
fn live_values_and_unknown_tool() {
    let mut c = ctx("live");
    let v = run(&mut c, "read_live_values", json!({})).unwrap();
    assert_eq!(v[0]["name"], "button.out");
    assert!(run(&mut c, "fly", json!({})).is_err());
}

#[test]
fn moves_a_block_and_reports_the_ports_in_view() {
    let mut c = ctx("move");
    run(
        &mut c,
        "add_block",
        json!({"type": "timer_on", "id": "delay"}),
    )
    .unwrap();
    run(
        &mut c,
        "move_block",
        json!({"id": "delay", "x": 3000.0, "y": 120.0}),
    )
    .unwrap();
    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    assert_eq!(schema["placement"]["delay"]["x"], 3000.0);
    assert_eq!(schema["view"]["delay"]["inputs"][0]["name"], "in");
    assert!(run(&mut c, "move_block", json!({"id": "nope", "x": 1, "y": 1})).is_err());
}

/// specs/canvas-rules: a block put onto another one jumps to the nearest free place.
#[test]
fn a_block_moved_onto_another_jumps_aside() {
    let mut c = ctx("move_onto");
    run(&mut c, "add_block", json!({"type": "timer_on", "id": "a"})).unwrap();
    run(&mut c, "add_block", json!({"type": "timer_on", "id": "b"})).unwrap();
    run(
        &mut c,
        "move_block",
        json!({"id": "a", "x": 3000, "y": 100}),
    )
    .unwrap();
    run(
        &mut c,
        "move_block",
        json!({"id": "b", "x": 3000, "y": 100}),
    )
    .unwrap();
    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    let at = |id: &str| {
        (
            schema["placement"][id]["x"].as_i64().unwrap(),
            schema["placement"][id]["y"].as_i64().unwrap(),
        )
    };
    assert_eq!(at("a"), (3000, 100));
    assert_ne!(at("b"), (3000, 100));
}

#[test]
fn parameter_becomes_an_input() {
    let mut c = ctx("param_input");
    run(&mut c, "add_block", json!({"type": "timer_on", "id": "t"})).unwrap();
    // Pins and unknown parameters are not inputs.
    assert!(run(
        &mut c,
        "set_param_input",
        json!({"block": "t", "param": "nope"})
    )
    .is_err());
    run(
        &mut c,
        "set_param_input",
        json!({"block": "t", "param": "time"}),
    )
    .unwrap();
    run(
        &mut c,
        "set_input_const",
        json!({"input": "t.time", "value": 750}),
    )
    .unwrap();
    run(
        &mut c,
        "set_input_const",
        json!({"input": "t.in", "value": true}),
    )
    .unwrap();
    let r = run(&mut c, "build", json!({})).unwrap();
    assert!(!r["modules"].as_array().unwrap().is_empty());
    run(
        &mut c,
        "set_param_input",
        json!({"block": "t", "param": "time", "on": false}),
    )
    .unwrap();
    assert!(c.project.logic.block("t").unwrap().param_in.is_empty());
}

#[test]
fn panel_commands_build_the_panel_step_by_step() {
    let mut c = ctx("panel_steps");
    // An empty panel: nothing bound, the free inputs and outputs of the project are listed.
    let r = run(&mut c, "get_panel", json!({})).unwrap();
    assert_eq!(r["devices"].as_array().unwrap().len(), 0);
    let free: Vec<&str> = r["free_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        free.contains(&"button") && free.contains(&"led"),
        "{free:?}"
    );
    // Designations are given by the kind.
    let a = run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "bind": "led", "load": "M1"}),
    )
    .unwrap();
    assert_eq!(a["id"], "K1");
    run(&mut c, "add_panel_device", json!({"kind": "motor"})).unwrap();
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "button", "id": "S1", "bind": "button"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.devices.len(), 3);
    assert_eq!(c.project.panel.device("K1").unwrap().bind, "led");
    // The number of poles is a small integer; null means all the conductors.
    let q = run(
        &mut c,
        "add_panel_device",
        json!({"kind": "breaker", "poles": 2}),
    )
    .unwrap();
    assert_eq!(
        c.project
            .panel
            .device(q["id"].as_str().unwrap())
            .unwrap()
            .poles,
        Some(2)
    );
    assert!(run(
        &mut c,
        "add_panel_device",
        json!({"kind": "breaker", "poles": 9})
    )
    .is_err());
    c.project
        .panel
        .devices
        .retain(|d| d.kind != crab_core::DeviceKind::Breaker);
    // Mistakes are refused and change nothing.
    let edits = c.edits;
    assert!(run(
        &mut c,
        "add_panel_device",
        json!({"kind": "motor", "id": "K1"})
    )
    .is_err());
    assert!(run(
        &mut c,
        "add_panel_device",
        json!({"kind": "motor", "id": "a b"})
    )
    .is_err());
    assert!(run(&mut c, "add_panel_device", json!({"kind": "teapot"})).is_err());
    assert!(run(
        &mut c,
        "set_panel_device",
        json!({"id": "Z9", "rating": "1"})
    )
    .is_err());
    assert_eq!(c.edits, edits);
    // A wrong binding is not refused (the panel is drawn while unfinished) but the check says so.
    let r = run(
        &mut c,
        "set_panel_device",
        json!({"id": "S1", "bind": "led"}),
    )
    .unwrap();
    assert!(!r["check"]["errors"].as_array().unwrap().is_empty());
    let r = run(
        &mut c,
        "set_panel_device",
        json!({"id": "S1", "bind": "button", "rating": "10 A"}),
    )
    .unwrap();
    assert!(r["check"]["errors"].as_array().unwrap().is_empty(), "{r}");
    // Renaming: what the device switches follows it.
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "M1", "new_id": "M2"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("K1").unwrap().load, "M2");
    // null clears.
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "S1", "rating": null}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("S1").unwrap().rating, "");
    // The comment is written, read back by get_panel and cleared by an empty string.
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "S1", "comment": "насос подпитки"}),
    )
    .unwrap();
    assert_eq!(
        c.project.panel.device("S1").unwrap().comment,
        "насос подпитки"
    );
    let panel = run(&mut c, "get_panel", json!({})).unwrap();
    let s1 = panel["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "S1")
        .unwrap();
    assert_eq!(s1["comment"], "насос подпитки");
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "S1", "comment": null}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("S1").unwrap().comment, "");
    // Removing clears the links to the device.
    run(&mut c, "remove_panel_device", json!({"id": "M2"})).unwrap();
    assert_eq!(c.project.panel.device("K1").unwrap().load, "");
    assert!(run(&mut c, "remove_panel_device", json!({"id": "M2"})).is_err());
    // Supply.
    run(&mut c, "set_panel_supply", json!({"supply": "ac400"})).unwrap();
    assert_eq!(c.project.panel.supply, crab_core::Supply::Ac400);
    assert!(run(&mut c, "set_panel_supply", json!({"supply": "110v"})).is_err());
    // The schema is untouched by all this.
    assert_eq!(
        c.project.logic,
        Project::load(repo_path("examples/button")).unwrap().logic
    );
}

#[test]
fn panel_links_and_sheet_places_are_made_by_hand() {
    let mut c = ctx("panel_links");
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "id": "K1"}),
    )
    .unwrap();
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "motor", "id": "M1"}),
    )
    .unwrap();

    // A hand wire to a terminal of the board is added and seen in the panel.
    let r = run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "K1:A2", "to": "A1:IO5"}),
    )
    .unwrap();
    assert_eq!(r["key"], "K1:A2>A1:IO5");
    assert_eq!(c.project.panel.links.len(), 1);
    let panel = run(&mut c, "get_panel", json!({})).unwrap();
    assert_eq!(panel["links"][0]["from"], "K1:A2");
    assert_eq!(panel["links"][0]["to"], "A1:IO5");

    // The same wire, in either order, is refused and changes nothing.
    let edits = c.edits;
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "K1:A2", "to": "A1:IO5"})
    )
    .unwrap_err()
    .contains("уже есть"));
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "A1:IO5", "to": "K1:A2"})
    )
    .is_err());
    // Bad ends: unknown device, bad format, the same terminal at both ends.
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "Z9:1", "to": "M1:L"})
    )
    .unwrap_err()
    .contains("Z9"));
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "K1A2", "to": "M1:L"})
    )
    .is_err());
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "K1:", "to": "M1:L"})
    )
    .is_err());
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "K1:A2", "to": "K1:A2"})
    )
    .is_err());
    assert_eq!(c.edits, edits);
    assert_eq!(c.project.panel.links.len(), 1);

    // A supply line is a valid end too.
    run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "M1:L", "to": "bus:L"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.links.len(), 2);
    // A line the panel does not have, a terminal the device does not have and a wire between two
    // lines are refused.
    for (from, to) in [("M1:L", "bus:L9"), ("K1:ZZ", "bus:0V"), ("bus:L", "bus:N")] {
        assert!(run(
            &mut c,
            "link_panel_terminals",
            json!({"from": from, "to": to})
        )
        .is_err());
    }
    assert_eq!(c.project.panel.links.len(), 2);

    // Removal works in either order; removing what is not there is refused.
    run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "A1:IO5", "to": "K1:A2", "remove": true}),
    )
    .unwrap();
    assert_eq!(c.project.panel.links.len(), 1);
    assert!(run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "K1:A2", "to": "A1:IO5", "remove": true}),
    )
    .is_err());

    // A device goes on a sheet by hand and comes off again; a part key counts its device.
    let p = run(
        &mut c,
        "place_panel_device",
        json!({"id": "K1", "sheet": "free:0", "x_mm": 50, "y_mm": 30}),
    )
    .unwrap();
    assert_eq!(p["placed"]["sheet"], "free:0");
    assert_eq!(p["placed"]["x_mm"], 50.0);
    assert_eq!(p["placed"]["y_mm"], 30.0);
    run(
        &mut c,
        "place_panel_device",
        json!({"id": "M1/coil", "sheet": "control:1", "x_mm": 10, "y_mm": 10}),
    )
    .unwrap();
    assert!(c.project.panel_layout.placed.contains_key("M1/coil"));
    // A wrong sheet, a missing place and an unknown device are refused.
    assert!(run(
        &mut c,
        "place_panel_device",
        json!({"id": "K1", "sheet": "lamp:0", "x_mm": 1, "y_mm": 1})
    )
    .unwrap_err()
    .contains("lamp"));
    assert!(run(
        &mut c,
        "place_panel_device",
        json!({"id": "K1", "sheet": "free:999", "x_mm": 1, "y_mm": 1})
    )
    .is_err());
    assert!(run(
        &mut c,
        "place_panel_device",
        json!({"id": "K1", "sheet": "free:0"})
    )
    .is_err());
    assert!(run(
        &mut c,
        "place_panel_device",
        json!({"id": "Z9", "sheet": "free:0", "x_mm": 1, "y_mm": 1})
    )
    .unwrap_err()
    .contains("Z9"));
    run(
        &mut c,
        "place_panel_device",
        json!({"id": "K1", "remove": true}),
    )
    .unwrap();
    assert!(!c.project.panel_layout.placed.contains_key("K1"));
    assert!(c.project.panel_layout.placed.contains_key("M1/coil"));
}

#[test]
fn building_the_panel_needs_devices_and_writes_a_pdf() {
    let mut c = ctx("panel_build");
    let out = c.lib_dir.join("щит.pdf");
    let args = json!({"out": out.to_str().unwrap(), "lang": "en", "format": "a4"});
    assert!(run(&mut c, "build_panel", args.clone())
        .unwrap_err()
        .contains("щит пуст"));
    for (kind, id, load) in [
        ("feed", "X1", ""),
        ("breaker", "Q1", "M1"),
        ("motor", "M1", ""),
    ] {
        run(
            &mut c,
            "add_panel_device",
            json!({"kind": kind, "id": id, "load": load}),
        )
        .unwrap();
    }
    assert!(run(&mut c, "build_panel", json!({"lang": "de"})).is_err());
    assert!(run(&mut c, "build_panel", json!({"format": "a0"})).is_err());
    // The PDF needs the `crablogic-pdf` helper; without it the command says why.
    match run(&mut c, "build_panel", args) {
        Ok(r) => {
            assert!(r["sheets"].as_u64().unwrap() >= 3);
            assert!(fs::metadata(&out).unwrap().len() > 1000);
            // The numbers of the wires are kept in the project.
            assert!(!c.project.panel.wire_numbers.is_empty());
        }
        Err(e) => assert!(!e.is_empty()),
    }
}

#[test]
fn panel_commands_are_offered_to_the_model() {
    let names: Vec<&str> = tools().iter().map(|t| t.name).collect();
    for n in crab_ai::panel::NAMES {
        assert!(names.contains(&n), "{n}");
    }
}

fn has_link(c: &Mem, from: &str, to: &str) -> bool {
    c.project
        .logic
        .links
        .iter()
        .any(|l| l.from.to_string() == from && l.to.to_string() == to)
}

#[test]
fn a_new_block_goes_into_a_link_in_one_edit() {
    let mut c = ctx("insert");
    let r = run(
        &mut c,
        "insert_block_in_link",
        json!({"to": "led.in", "type": "not"}),
    )
    .unwrap();
    assert_eq!(r["result"], "spliced");
    let id = r["id"].as_str().unwrap().to_owned();
    assert_eq!(c.edits, 1);
    assert!(!has_link(&c, "button.out", "led.in"));
    assert!(has_link(&c, "button.out", &format!("{id}.in")));
    assert!(has_link(&c, &format!("{id}.out"), "led.in"));
}

#[test]
fn a_block_of_the_schema_goes_into_a_link_and_a_branch_is_reported() {
    let mut c = ctx("insert-existing");
    run(
        &mut c,
        "add_block",
        json!({"type": "digital_out", "id": "lamp"}),
    )
    .unwrap();
    let r = run(
        &mut c,
        "insert_block_in_link",
        json!({"to": "led.in", "block": "lamp"}),
    )
    .unwrap();
    assert_eq!(r["result"], "branch");
    assert!(has_link(&c, "button.out", "led.in"));
    assert!(has_link(&c, "button.out", "lamp.in"));
}

#[test]
fn a_refused_insertion_changes_nothing() {
    let mut c = ctx("insert-refused");
    let before = c.project.clone();
    let err = run(
        &mut c,
        "insert_block_in_link",
        json!({"to": "led.en", "type": "not"}),
    )
    .unwrap_err();
    assert!(err.contains("led.en"), "{err}");
    assert_eq!(c.project, before);
    // Exactly one of `block` and `type`.
    assert!(run(&mut c, "insert_block_in_link", json!({"to": "led.in"})).is_err());
}

#[test]
fn panel_commands_add_and_change_auxiliary_contacts() {
    use crab_core::{ContactForm, DeviceKind};
    let mut c = ctx("panel_aux");
    run(&mut c, "add_panel_device", json!({"kind": "breaker"})).unwrap();
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "bind": "led"}),
    )
    .unwrap();
    // A contact needs the device it belongs to; the designation follows from it.
    assert!(run(&mut c, "add_panel_device", json!({"kind": "aux"})).is_err());
    let a = run(
        &mut c,
        "add_panel_device",
        json!({"kind": "aux", "of": "Q1", "form": "nc"}),
    )
    .unwrap();
    assert_eq!(a["id"], "Q1_1");
    let b = run(
        &mut c,
        "add_panel_device",
        json!({"kind": "aux", "of": "Q1", "bind": "button"}),
    )
    .unwrap();
    assert_eq!(b["id"], "Q1_2");
    let first = c.project.panel.device("Q1_1").unwrap();
    assert_eq!(
        (first.kind, first.of.as_str(), first.form),
        (DeviceKind::Aux, "Q1", ContactForm::Nc)
    );
    // Wrong forms are refused.
    assert!(run(
        &mut c,
        "set_panel_device",
        json!({"id": "Q1_1", "form": "open"})
    )
    .is_err());
    // A coil in series takes the contact off the input of the board.
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "Q1_2", "series": "K1"}),
    )
    .unwrap();
    let second = c.project.panel.device("Q1_2").unwrap();
    assert_eq!((second.series.as_str(), second.bind.as_str()), ("K1", ""));
    // The check names a contact of a device that is not there.
    let r = run(
        &mut c,
        "add_panel_device",
        json!({"kind": "aux", "of": "Z9"}),
    )
    .unwrap();
    let errors = r["check"]["errors"].to_string();
    assert!(errors.contains("нет аппарата"), "{errors}");
    // The contacts go with their device.
    run(&mut c, "remove_panel_device", json!({"id": "Q1"})).unwrap();
    assert!(c.project.panel.device("Q1_1").is_none());
    assert!(c.project.panel.device("Q1_2").is_none());
    // A terminal block can stand in the chain: the designation may have a dot.
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "terminal", "id": "X1.1"}),
    )
    .unwrap();
    assert!(c.project.panel.device("X1.1").is_some());
}

#[test]
fn move_panel_symbol_stores_and_resets_the_offset() {
    let mut c = ctx("panel_move");
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "id": "K1"}),
    )
    .unwrap();
    // Millimetres in, quarter millimetres stored; the answer gives the stored offset back.
    let r = run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K1", "dx_mm": 10}),
    )
    .unwrap();
    assert_eq!(c.project.panel_layout.shift("power:K1"), (40.0, 0.0));
    assert_eq!(r["dx_mm"], json!(10.0));
    assert_eq!(r["view"], "power");
    let g = run(&mut c, "get_panel", json!({})).unwrap();
    assert_eq!(
        g["layout"],
        json!([{"key": "power:K1", "dx_mm": 10.0, "dy_mm": 0.0}])
    );
    // The control view has its own offset; the value is absolute, not added.
    run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K1", "view": "control", "dy_mm": -2.5}),
    )
    .unwrap();
    assert_eq!(c.project.panel_layout.shift("control:K1"), (0.0, -10.0));
    run(&mut c, "move_panel_symbol", json!({"id": "K1", "dx_mm": 5})).unwrap();
    assert_eq!(c.project.panel_layout.shift("power:K1"), (20.0, 0.0));
    // Reset returns the symbol to its automatic place.
    run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K1", "reset": true}),
    )
    .unwrap();
    assert_eq!(c.project.panel_layout.shift("power:K1"), (0.0, 0.0));
    let g = run(&mut c, "get_panel", json!({})).unwrap();
    assert_eq!(g["layout"].as_array().unwrap().len(), 1, "{g}");
    // Refusals: no such device, another view, a number that is not one.
    assert!(run(&mut c, "move_panel_symbol", json!({"id": "Z9", "dx_mm": 1})).is_err());
    assert!(run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K1", "view": "bus", "dx_mm": 1})
    )
    .is_err());
    assert!(run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K1", "dx_mm": "x"})
    )
    .is_err());
}

#[test]
fn reconnect_panel_device_checks_and_is_atomic() {
    let mut c = ctx("panel_reconnect");
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "breaker", "id": "Q1"}),
    )
    .unwrap();
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "id": "K1"}),
    )
    .unwrap();
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "motor", "id": "M1"}),
    )
    .unwrap();
    // The breaker feeds the contactor: the breaker names it in its load.
    let r = run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "K1", "fed_by": "Q1"}),
    )
    .unwrap();
    assert_eq!(r["ok"], true);
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "K1");
    // null takes the supply away again.
    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "K1", "fed_by": null}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "");
    // A contactor is bound to an output of the board; an empty string clears it.
    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "K1", "bind": "led"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("K1").unwrap().bind, "led");
    // A contactor on an input is refused, and the feed given in the same call is not applied.
    let err = run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "K1", "fed_by": "Q1", "bind": "button"}),
    );
    assert!(err.is_err());
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "");
    assert_eq!(c.project.panel.device("K1").unwrap().bind, "led");
    // Without any connection the call is refused; so is an unknown device.
    assert!(run(&mut c, "reconnect_panel_device", json!({"id": "K1"})).is_err());
    assert!(run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "Z9", "fed_by": null})
    )
    .is_err());
    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "K1", "bind": ""}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("K1").unwrap().bind, "");
}

#[test]
fn reconnect_panel_device_branches_when_parent_already_has_load() {
    let mut c = ctx("panel_reconnect_branch");
    for id in ["Q1", "Q2", "Q3"] {
        run(
            &mut c,
            "add_panel_device",
            json!({"kind": "breaker", "id": id}),
        )
        .unwrap();
    }
    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "Q2", "fed_by": "Q1"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "Q2");

    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "Q3", "fed_by": "Q1"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "Q2");
    assert_eq!(c.project.panel.device("Q3").unwrap().from, "Q1");

    // Disconnecting keeps the symbol placed if it was drawn, clears its feeder, and sets free.
    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "Q2", "disconnected": true}),
    )
    .unwrap();
    assert!(c.project.panel.device("Q2").unwrap().free);
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "");
    assert!(c.project.panel_layout.placed.contains_key("Q2"));

    // Sentinel "?" in fed_by also disconnects, and reconnecting clears free.
    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "Q3", "fed_by": "?"}),
    )
    .unwrap();
    assert!(c.project.panel.device("Q3").unwrap().free);
    assert_eq!(c.project.panel.device("Q3").unwrap().from, "");

    run(
        &mut c,
        "reconnect_panel_device",
        json!({"id": "Q2", "fed_by": "Q1"}),
    )
    .unwrap();
    assert!(!c.project.panel.device("Q2").unwrap().free);
    assert_eq!(c.project.panel.device("Q1").unwrap().load, "Q2");
}

#[test]
fn renaming_a_panel_device_keeps_its_place_on_the_sheet() {
    let mut c = ctx("panel_rename_layout");
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "id": "K1"}),
    )
    .unwrap();
    run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K1", "dx_mm": 10}),
    )
    .unwrap();
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "K1", "new_id": "K5"}),
    )
    .unwrap();
    assert_eq!(c.project.panel_layout.shift("power:K5"), (40.0, 0.0));
    assert_eq!(c.project.panel_layout.shift("power:K1"), (0.0, 0.0));
    // An offset beyond any sheet is refused.
    assert!(run(
        &mut c,
        "move_panel_symbol",
        json!({"id": "K5", "dx_mm": 1e38})
    )
    .is_err());
}

#[test]
fn panel_modules_are_added_from_the_elements_and_wired_to_their_terminals() {
    use crab_core::panel_element::{ElementDef, ElementField, GroupKind, Side, TerminalGroup};
    let mut c = ctx("modules");
    let element = ElementDef {
        id: "thermo2".into(),
        name: "Терморегулятор".into(),
        prefix: "A".into(),
        group: String::new(),
        svg: String::new(),
        grid: Default::default(),
        power_phases: None,
        fields: vec![ElementField {
            name: "article".into(),
            caption: "Артикул".into(),
        }],
        groups: vec![
            TerminalGroup {
                caption: "Питание".into(),
                kind: GroupKind::Power,
                side: Side::Top,
                terminals: vec!["L".into(), "N".into()],
            },
            TerminalGroup {
                caption: "RS-485".into(),
                kind: GroupKind::Bus,
                side: Side::Bottom,
                terminals: vec!["A".into(), "B".into()],
            },
        ],
    };
    element
        .write(&c.lib_dir.join("panel").join("thermo2"))
        .unwrap();

    // The model sees the element with its terminals.
    let r = run(&mut c, "list_panel_elements", json!({})).unwrap();
    assert_eq!(r["elements"][0]["id"], "thermo2");
    assert_eq!(r["elements"][0]["groups"][1]["terminals"][0], "A");

    let r = run(
        &mut c,
        "add_panel_module",
        json!({"element": "thermo2", "data": {"article": "ТРМ-202"}}),
    )
    .unwrap();
    assert_eq!(r["id"], "A1");
    let r = run(&mut c, "add_panel_module", json!({"element": "thermo2"})).unwrap();
    assert_eq!(r["id"], "A2");
    // The copy of the element is in the project, once.
    assert_eq!(c.project.panel.elements.len(), 1);
    assert_eq!(
        c.project.panel.device("A1").unwrap().data["article"],
        "ТРМ-202"
    );

    // A bus goes to the same bus terminal; the other way is an error of the check.
    run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "A1:A", "to": "A2:A"}),
    )
    .unwrap();
    let r = run(
        &mut c,
        "link_panel_terminals",
        json!({"from": "A1:A", "to": "A2:B"}),
    )
    .unwrap();
    assert!(r["check"]["errors"].to_string().contains("одноимённым"));

    // The data of a module is changed by set_panel_device; a field the element has not is refused.
    run(
        &mut c,
        "set_panel_device",
        json!({"id": "A2", "data": {"article": "X-1"}}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device("A2").unwrap().data["article"], "X-1");
    assert!(run(
        &mut c,
        "set_panel_device",
        json!({"id": "A2", "data": {"nothing": "1"}}),
    )
    .unwrap_err()
    .contains("нет поля"));
    assert!(run(&mut c, "add_panel_module", json!({"element": "gone"}))
        .unwrap_err()
        .contains("нет элемента"));
}

#[test]
fn free_texts_are_put_changed_and_removed() {
    let mut c = ctx("panel_texts");
    let made = run(
        &mut c,
        "set_panel_text",
        json!({"sheet": "free:0", "x_mm": 20, "y_mm": 30, "text": "Шкаф 1\nВвод"}),
    )
    .unwrap();
    let id = made["text_id"].as_u64().unwrap();
    assert_eq!(made["text"]["x_mm"], 20.0);
    assert_eq!(made["text"]["text"], "Шкаф 1\nВвод");
    // Changed: only the fields given.
    run(
        &mut c,
        "set_panel_text",
        json!({"text_id": id, "size": 24, "bold": true}),
    )
    .unwrap();
    let panel = run(&mut c, "get_panel", json!({})).unwrap();
    let t = &panel["texts"][0];
    assert_eq!(
        (t["size"].clone(), t["bold"].clone()),
        (json!(24.0), json!(true))
    );
    assert_eq!(t["text"], "Шкаф 1\nВвод");
    // Refused: no place for a new one, a size out of range, an unknown id.
    assert!(run(
        &mut c,
        "set_panel_text",
        json!({"sheet": "free:0", "text": "a"})
    )
    .is_err());
    assert!(run(
        &mut c,
        "set_panel_text",
        json!({"text_id": id, "size": 100})
    )
    .is_err());
    assert!(run(
        &mut c,
        "set_panel_text",
        json!({"text_id": 77, "text": "a"})
    )
    .is_err());
    run(
        &mut c,
        "set_panel_text",
        json!({"text_id": id, "remove": true}),
    )
    .unwrap();
    assert!(c.project.panel_layout.texts.is_empty());
}

#[test]
fn delete_from_sheet_keeps_tag_and_removes_ordinary_block() {
    let mut c = ctx("delete_sheet");
    assert!(c.project.layout.blocks.contains_key("button"));
    // A tag leaves the sheet but stays in the project.
    let r = run(&mut c, "delete_from_sheet", json!({"id": "button"})).unwrap();
    assert_eq!(r["ok"], true);
    assert!(c.project.logic.block("button").is_some());
    assert!(!c.project.layout.blocks.contains_key("button"));
    // An ordinary block is removed.
    run(
        &mut c,
        "add_block",
        json!({"type": "timer_on", "id": "delay"}),
    )
    .unwrap();
    run(&mut c, "delete_from_sheet", json!({"id": "delay"})).unwrap();
    assert!(c.project.logic.block("delay").is_none());
    // An unknown id is refused in Russian and changes nothing.
    let edits = c.edits;
    let err = run(&mut c, "delete_from_sheet", json!({"id": "nope"})).unwrap_err();
    assert_eq!(err, "нет блока «nope»");
    assert_eq!(c.edits, edits);
}

#[test]
fn place_on_sheet_places_tag_and_copies_placed_tag() {
    let mut c = ctx("place_sheet");
    run(&mut c, "delete_from_sheet", json!({"id": "button"})).unwrap();
    // An unplaced tag takes the place itself.
    let r = run(
        &mut c,
        "place_on_sheet",
        json!({"id": "button", "sheet": 1, "x": 50.0, "y": 60.0}),
    )
    .unwrap();
    assert_eq!(r["id"], "button");
    assert_eq!(c.project.layout.blocks["button"].x, 50);
    assert_eq!(c.project.layout.blocks["button"].y, 60);
    // A placed tag gets a copy.
    let r = run(
        &mut c,
        "place_on_sheet",
        json!({"id": "button", "sheet": 1, "x": 200.0, "y": 60.0}),
    )
    .unwrap();
    assert_eq!(r["id"], "button_2");
    let copy = c.project.logic.block("button_2").unwrap();
    assert_eq!(copy.tag.as_deref(), Some("button"));
    assert_eq!(c.project.layout.blocks["button_2"].x, 200);
    assert!(run(
        &mut c,
        "place_on_sheet",
        json!({"id": "nope", "sheet": 1, "x": 0, "y": 0})
    )
    .unwrap_err()
    .contains("нет блока"));
}

#[test]
fn remove_tag_removes_tag_with_copies() {
    let mut c = ctx("remove_tag");
    run(
        &mut c,
        "place_on_sheet",
        json!({"id": "button", "sheet": 1, "x": 200.0, "y": 60.0}),
    )
    .unwrap();
    assert!(c.project.logic.block("button_2").is_some());
    // A copy names its tag: both go.
    run(&mut c, "remove_tag", json!({"id": "button_2"})).unwrap();
    assert!(c.project.logic.block("button").is_none());
    assert!(c.project.logic.block("button_2").is_none());
    // A block that is not a tag is refused.
    run(&mut c, "add_block", json!({"type": "not", "id": "inv"})).unwrap();
    let err = run(&mut c, "remove_tag", json!({"id": "inv"})).unwrap_err();
    assert!(err.contains("не тег"), "{err}");
    assert!(c.project.logic.block("inv").is_some());
}

#[test]
fn variable_block_takes_given_point() {
    let mut c = ctx("var_xy");
    run(
        &mut c,
        "set_variable",
        json!({"name": "limit", "type": "float", "init": 22.5}),
    )
    .unwrap();
    run(
        &mut c,
        "add_variable_block",
        json!({"var": "limit", "write": false, "x": 111.0, "y": 222.0}),
    )
    .unwrap();
    assert_eq!(c.project.layout.blocks["limit_r1"].x, 111);
    assert_eq!(c.project.layout.blocks["limit_r1"].y, 222);
}

/// The feed mark (`main`), the PE mark (`no_pe`) and the terminal a sensor goes through
/// (`via`) are set by set_panel_device; one feed per panel: a new main takes the mark away.
#[test]
fn panel_marks_are_set_and_the_feed_is_one() {
    let mut c = ctx("panel_marks");
    let a = run(&mut c, "add_panel_device", json!({"kind": "breaker"})).unwrap();
    let first = a["id"].as_str().unwrap().to_owned();
    let b = run(&mut c, "add_panel_device", json!({"kind": "switch"})).unwrap();
    let second = b["id"].as_str().unwrap().to_owned();
    run(
        &mut c,
        "set_panel_device",
        json!({"id": first, "main": true}),
    )
    .unwrap();
    assert!(c.project.panel.device(&first).unwrap().main);
    run(
        &mut c,
        "set_panel_device",
        json!({"id": second, "main": true}),
    )
    .unwrap();
    assert!(c.project.panel.device(&second).unwrap().main);
    assert!(
        !c.project.panel.device(&first).unwrap().main,
        "one feed per panel"
    );
    run(
        &mut c,
        "set_panel_device",
        json!({"id": second, "main": false}),
    )
    .unwrap();
    assert!(!c.project.panel.device(&second).unwrap().main);

    // A breaker takes a bind to a tag of the project like any device does.
    run(
        &mut c,
        "set_panel_device",
        json!({"id": first, "bind": "button"}),
    )
    .unwrap();
    assert_eq!(c.project.panel.device(&first).unwrap().bind, "button");
    let t = run(&mut c, "add_panel_device", json!({"kind": "terminal"})).unwrap();
    let term = t["id"].as_str().unwrap().to_owned();
    run(
        &mut c,
        "set_panel_device",
        json!({"id": term, "no_pe": true}),
    )
    .unwrap();
    assert!(c.project.panel.device(&term).unwrap().no_pe);
    assert!(run(
        &mut c,
        "set_panel_device",
        json!({"id": term, "main": "да"})
    )
    .is_err());
}

#[test]
fn a_contactor_takes_its_coil_id_and_a_relay_keeps_no_load() {
    let mut c = ctx("panel_contacts");
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "id": "K1"}),
    )
    .unwrap();
    run(
        &mut c,
        "add_panel_device",
        json!({"kind": "relay", "id": "K2"}),
    )
    .unwrap();
    // A relay that feeds a load (as stored before the rule): the load moves to its contacts.
    c.project
        .panel
        .devices
        .iter_mut()
        .find(|d| d.id == "K2")
        .unwrap()
        .load = "E1".into();
    let r = run(&mut c, "set_panel_device", json!({"id": "K1", "of": "K2"})).unwrap();
    assert_eq!(r["id"], "K2.1");
    assert!(c.project.panel.device("K1").is_none());
    let k = c.project.panel.device("K2.1").unwrap();
    assert_eq!((k.of.as_str(), k.load.as_str()), ("K2", "E1"));
    assert!(c.project.panel.device("K2").unwrap().load.is_empty());
    // A new contactor with an «of» is bound the same way.
    let a = run(
        &mut c,
        "add_panel_device",
        json!({"kind": "contactor", "of": "K2"}),
    )
    .unwrap();
    assert_eq!(a["id"], "K2.2");
    // A relay cannot feed a load; nothing changes.
    let err = run(
        &mut c,
        "set_panel_device",
        json!({"id": "K2", "load": "E1"}),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "-K2: катушка реле не питает другие устройства; подключите нагрузку к его контактам"
    );
    assert!(c.project.panel.device("K2").unwrap().load.is_empty());
    // An auxiliary contact takes its relay's designation; a contactor is not its owner.
    c.project.panel.devices.push(
        toml::from_str::<crab_core::Panel>(
            "[[device]]
id = \"K_1\"
kind = \"aux\"
",
        )
        .unwrap()
        .devices
        .remove(0),
    );
    let r = run(&mut c, "set_panel_device", json!({"id": "K_1", "of": "K2"})).unwrap();
    assert_eq!(r["id"], "K2_1");
    assert!(run(
        &mut c,
        "set_panel_device",
        json!({"id": "K2_1", "of": "K2.1"})
    )
    .is_err());
    assert!(run(
        &mut c,
        "add_panel_device",
        json!({"kind": "aux", "of": "K2.1"})
    )
    .is_err());
}

/// specs/canvas-rules: «Разложить без наложений» moves blocks apart, keeping their order.
#[test]
fn untangle_sheet_moves_overlapping_blocks_apart() {
    let mut c = ctx("untangle");
    run(&mut c, "add_block", json!({"type": "timer_on", "id": "a"})).unwrap();
    run(&mut c, "add_block", json!({"type": "timer_on", "id": "b"})).unwrap();
    c.project.layout.blocks.get_mut("a").unwrap().x = 3000;
    c.project.layout.blocks.get_mut("a").unwrap().y = 100;
    c.project.layout.blocks.get_mut("b").unwrap().x = 3010;
    c.project.layout.blocks.get_mut("b").unwrap().y = 100;
    let v = run(&mut c, "untangle_sheet", json!({"sheet": 1})).unwrap();
    assert!(v["moved"].as_u64().unwrap() >= 1, "{v}");
    let (a, b) = (c.project.layout.blocks["a"], c.project.layout.blocks["b"]);
    assert!(b.x > a.x, "order kept");
    assert!(run(&mut c, "untangle_sheet", json!({})).is_err());
}

/// specs/canvas-rules: «выполнить после» sets the order of blocks with no link between them.
#[test]
fn order_after_and_order_remove() {
    let mut c = ctx("order");
    run(&mut c, "add_block", json!({"type": "not", "id": "first"})).unwrap();
    run(&mut c, "add_block", json!({"type": "not", "id": "second"})).unwrap();
    run(
        &mut c,
        "order_after",
        json!({"after": "first", "before": "second"}),
    )
    .unwrap();
    assert_eq!(c.project.logic.order.len(), 1);
    // The same link twice is kept once; a missing block is refused.
    run(
        &mut c,
        "order_after",
        json!({"after": "first", "before": "second"}),
    )
    .unwrap();
    assert_eq!(c.project.logic.order.len(), 1);
    assert!(run(
        &mut c,
        "order_after",
        json!({"after": "first", "before": "ghost"})
    )
    .is_err());
    run(
        &mut c,
        "order_remove",
        json!({"after": "first", "before": "second"}),
    )
    .unwrap();
    assert!(c.project.logic.order.is_empty());
}

#[test]
fn save_and_list_panel_element() {
    let mut c = ctx("custom_elem");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="1" y="1" width="8" height="8"/></svg>"#;
    let r = run(
        &mut c,
        "save_panel_element",
        json!({
            "name": "Терморегулятор",
            "prefix": "A",
            "cols": 5,
            "rows": 3,
            "pins": [
                {"side": "top", "cell": 0, "kind": "power", "name": "L", "caption": "Питание"},
                {"side": "top", "cell": 1, "kind": "power", "name": "N", "caption": ""},
                {"side": "bottom", "cell": 0, "kind": "bus", "name": "A", "caption": "RS-485"},
            ],
            "fields": [{"name": "article", "caption": "Артикул"}],
            "svg": svg,
            "svg_at": {"x": 1.0, "y": 1.0, "w": 3.0, "h": 1.0, "angle": 90.0},
            "frameless": true,
            "power_phases": 3,
        }),
    )
    .unwrap();
    let id1 = r["id"].as_str().unwrap().to_owned();
    assert!(!id1.is_empty());
    assert!(crab_core::ident::is_valid_ident(&id1));

    // Element without pins is refused by def.validate().
    assert!(run(
        &mut c,
        "save_panel_element",
        json!({"name": "Пустой", "prefix": "A", "cols": 4, "rows": 2, "pins": []}),
    )
    .is_err());

    // Saving a second element with the same Cyrillic name gets a unique suffix.
    let r2 = run(
        &mut c,
        "save_panel_element",
        json!({
            "name": "Терморегулятор",
            "prefix": "A",
            "cols": 4,
            "rows": 2,
            "pins": [{"side": "top", "cell": 0, "kind": "power", "name": "L", "caption": ""}],
        }),
    )
    .unwrap();
    assert_eq!(r2["id"], format!("{id1}_2"));

    // list_panel_elements returns grid dimensions, pins, svg, svg_at, frameless, and removable.
    let listed = run(&mut c, "list_panel_elements", json!({})).unwrap();
    let el = listed["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id1)
        .unwrap();
    assert_eq!(el["cols"], 5);
    assert_eq!(el["rows"], 3);
    assert_eq!(el["pins"].as_array().unwrap().len(), 3);
    assert_eq!(el["pins"][0]["kind"], "power");
    assert_eq!(el["pins"][2]["kind"], "bus");
    assert_eq!(el["svg"], svg);
    assert_eq!(el["svg_at"]["angle"], 90.0);
    assert_eq!(el["frameless"], true);
    assert_eq!(el["power_phases"], 3);
    assert_eq!(el["removable"], true);

    // Updating the element syncs its copy inside the open project if a module uses it.
    run(&mut c, "add_panel_module", json!({"element": id1})).unwrap();
    assert_eq!(c.project.panel.elements[0].name, "Терморегулятор");
    run(
        &mut c,
        "save_panel_element",
        json!({
            "id": id1,
            "name": "Терморегулятор 2",
            "prefix": "A",
            "cols": 5,
            "rows": 3,
            "pins": [
                {"side": "top", "cell": 0, "kind": "power", "name": "L", "caption": "Питание"},
            ],
        }),
    )
    .unwrap();
    assert_eq!(c.project.panel.elements[0].name, "Терморегулятор 2");
}

/// A tag added from the tree (`placed: false`) exists in the project but has no place on a sheet.
#[test]
fn add_block_unplaced_leaves_no_layout_entry() {
    let mut c = ctx("add_unplaced");
    run(
        &mut c,
        "add_block",
        json!({"type": "timer_on", "id": "u", "placed": false}),
    )
    .unwrap();
    assert!(c.project.logic.block("u").is_some());
    assert!(!c.project.layout.blocks.contains_key("u"));
    // The check of the schema runs on a block without layout and must not fail.
    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    assert!(schema["placement"].get("u").is_none());
}

#[test]
fn add_block_default_is_placed() {
    let mut c = ctx("add_placed");
    run(&mut c, "add_block", json!({"type": "timer_on", "id": "p"})).unwrap();
    assert!(c.project.layout.blocks.contains_key("p"));
    run(
        &mut c,
        "add_block",
        json!({"type": "timer_on", "id": "q", "placed": true}),
    )
    .unwrap();
    assert!(c.project.layout.blocks.contains_key("q"));
}

/// The model cannot send the modules to a board other than the one saved in the project.
#[test]
fn upload_goes_only_to_the_project_board() {
    let mut c = ctx("upload-port");
    c.project.config.board.port = Some("COM5".into());
    c.project.config.board.host = Some("192.168.1.5".into());
    let foreign = |c: &mut Mem, port: &str| run(c, "upload", json!({"port": port})).unwrap_err();
    for port in ["10.0.0.9", "tcp:evil", "COM7"] {
        assert!(
            foreign(&mut c, port).contains("адрес платы берётся из проекта"),
            "{port}"
        );
    }
    // The saved link and no port reach the context.
    for port in ["com5", "192.168.1.5", "tcp:192.168.1.5"] {
        assert_eq!(foreign(&mut c, port), "заливка в тестах не нужна", "{port}");
    }
    assert_eq!(
        run(&mut c, "upload", json!({})).unwrap_err(),
        "заливка в тестах не нужна"
    );
}

/// Commands that write the user library are not undone with the project: no batch for them.
#[test]
fn library_writes_stay_out_of_a_batch() {
    let mut c = ctx("batch-outside");
    for name in ["save_panel_element", "remove_panel_element"] {
        let err = run(
            &mut c,
            "batch",
            json!({"commands": [{"name": name, "args": {"id": "x"}}]}),
        )
        .unwrap_err();
        assert!(err.contains("в пачку не входит"), "{name}: {err}");
    }
}

/// Removing a user element moves it into `.trash` of the user library, not out of the disk.
#[test]
fn removed_panel_element_goes_to_the_trash() {
    let mut c = ctx("elem_trash");
    let r = run(
        &mut c,
        "save_panel_element",
        json!({
            "name": "Клеммник",
            "prefix": "X",
            "cols": 4,
            "rows": 2,
            "pins": [{"side": "top", "cell": 0, "kind": "power", "name": "L", "caption": ""}],
        }),
    )
    .unwrap();
    let id = r["id"].as_str().unwrap().to_owned();
    let r = run(&mut c, "remove_panel_element", json!({"id": id})).unwrap();
    let trash = PathBuf::from(r["trash"].as_str().unwrap());
    assert!(trash.starts_with(c.lib_dir.join(".trash")));
    assert!(trash.join(crab_core::panel_element::ELEMENT_FILE).is_file());
    assert!(!crab_core::panel_element::elements_dir(&c.lib_dir)
        .join(&id)
        .exists());
}

#[test]
fn wire_bend_y_is_set_apart_from_bend() {
    let mut c = ctx("wire_bend_y");
    let key = "led.in";
    run(&mut c, "set_wire_bend_y", json!({"to": key, "y": 40.0})).unwrap();
    assert_eq!(c.project.layout.wires[key].bend_y, Some(40.0));
    // The vertical segment is set on its own and keeps the horizontal one.
    run(&mut c, "set_wire_bend", json!({"to": key, "x": 120.0})).unwrap();
    assert_eq!(c.project.layout.wires[key].bend, Some(120.0));
    assert_eq!(c.project.layout.wires[key].bend_y, Some(40.0));
    // Null brings back the automatic path for that segment only.
    run(&mut c, "set_wire_bend_y", json!({"to": key, "y": null})).unwrap();
    assert_eq!(c.project.layout.wires[key].bend_y, None);
    assert_eq!(c.project.layout.wires[key].bend, Some(120.0));
    run(&mut c, "set_wire_bend", json!({"to": key, "x": null})).unwrap();
    assert!(!c.project.layout.wires.contains_key(key));
    // No link into the input: refused.
    assert!(run(
        &mut c,
        "set_wire_bend_y",
        json!({"to": "button.out", "y": 1.0})
    )
    .is_err());
}

#[test]
fn the_schema_view_lists_the_ports_of_variable_blocks() {
    let mut c = ctx("var-view");
    run(
        &mut c,
        "set_variable",
        json!({"name": "level", "type": "int"}),
    )
    .unwrap();
    let made = run(
        &mut c,
        "add_variable_block",
        json!({"var": "level", "write": false}),
    )
    .unwrap();
    let id = made["id"].as_str().unwrap();
    let schema = run(&mut c, "get_schema", json!({})).unwrap();
    assert_eq!(schema["view"][id]["outputs"][0]["type"], "int");
}

#[test]
fn var_write_enable() {
    let mut c = ctx("write_enable");
    run(
        &mut c,
        "set_variable",
        json!({"name": "limit", "type": "float"}),
    )
    .unwrap();
    let id = run(
        &mut c,
        "add_variable_block",
        json!({"var": "limit", "write": false}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    run(
        &mut c,
        "set_var_write_enable",
        json!({"block": id, "on": true}),
    )
    .unwrap();
    let block = c.project.logic.block(&id).unwrap();
    assert_eq!(block.kind, "var_set");
    assert_eq!(
        block.params.get("write_enable"),
        Some(&ParamValue::Bool(true))
    );
    run(
        &mut c,
        "set_var_write_enable",
        json!({"block": id, "on": false}),
    )
    .unwrap();
    assert!(!c
        .project
        .logic
        .block(&id)
        .unwrap()
        .params
        .contains_key("write_enable"));
    assert!(run(&mut c, "set_var_write_enable", json!({"block": id})).is_err());
}
