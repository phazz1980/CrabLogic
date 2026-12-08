//! A block with its own `block.wasm` (a hardware driver, `specs/wasm-drivers`) is pasted into
//! the sheet module: its inputs, parameters, outputs, memory, globals and `init` work, its bus
//! calls reach the master with pointers moved into its memory window, and its resources are
//! claimed before its `init`.

use std::path::{Path, PathBuf};

use crab_codegen::Program;
use crab_core::{Library, Project};
use crab_sim::mcu::{Manifest, McuModule, Word};

const DRIVER: &str = r#"(module
  (import "crab" "input_f" (func $in (param i32) (result f32)))
  (import "crab" "param_i" (func $param_i (param i32) (result i32)))
  (import "crab" "param_f" (func $param_f (param i32) (result f32)))
  (import "crab" "output_f" (func $out_f (param i32 f32)))
  (import "crab" "output_i" (func $out_i (param i32 i32)))
  (import "bus" "i2c_read" (func $rd (param i32 i32 i32) (result i32)))
  (memory 1)
  (global $n (mut i32) (i32.const 0))
  (global $hb i32 (i32.const 256))
  (export "__heap_base" (global $hb))
  (data (i32.const 64) "\00\00\c8\42")
  (func (export "init")
    (global.set $n (i32.add (i32.const 10) (i32.trunc_f32_s (call $param_f (i32.const 1))))))
  (func (export "step") (param i32)
    (global.set $n (i32.add (global.get $n) (i32.const 1)))
    (call $out_f (i32.const 0)
      (f32.add (f32.mul (call $in (i32.const 0)) (f32.const 2)) (call $param_f (i32.const 1))))
    (call $out_f (i32.const 1)
      (f32.add (f32.load (i32.const 64)) (f32.convert_i32_s (global.get $n))))
    (drop (call $rd (call $param_i (i32.const 0)) (i32.const 128) (i32.const 2)))
    (call $out_i (i32.const 2)
      (i32.or (i32.shl (i32.load8_u (i32.const 128)) (i32.const 8))
              (i32.load8_u (i32.const 129))))
    (loop $l (br_if $l (i32.const 0)))))"#;

const BLOCK: &str = r#"[block]
type = "drv"
name = "Датчик"
group = "Тест"

[[input]]
name = "x"
type = "float"
default = 1.5

[[output]]
name = "a"
type = "float"

[[output]]
name = "b"
type = "float"

[[output]]
name = "raw"
type = "int"

[[param]]
name = "address"
type = "int"
default = 118
bus = "i2c-address"

[[param]]
name = "offset"
type = "float"
default = 0.25

[[param]]
name = "sda"
type = "pin"
mode = "io"
default = 21
bus = "i2c-sda"

[[param]]
name = "scl"
type = "pin"
mode = "out"
default = 22
bus = "i2c-scl"
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn setup(root: &Path, logic: &str) -> (Library, Project) {
    let _ = std::fs::remove_dir_all(root);
    let lib_dir = root.join("lib");
    write(&lib_dir.join("drv/block.toml"), BLOCK);
    std::fs::write(
        lib_dir.join("drv/block.wasm"),
        wat::parse_str(DRIVER).unwrap(),
    )
    .unwrap();
    let (lib, errors) = Library::load(&lib_dir).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let dir = root.join("project");
    write(
        &dir.join("project.toml"),
        "[project]\nname = \"driver_module\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n",
    );
    write(&dir.join("logic.toml"), logic);
    (lib, Project::load(&dir).unwrap())
}

fn temp_root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("crab_{name}_{}", std::process::id()))
}

#[test]
fn driver_runs_inside_the_sheet_module() {
    let root = temp_root("driver_module");
    let (lib, project) = setup(&root, "[[block]]\nid = \"sensor\"\ntype = \"drv\"\n");
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    wasmparser::Validator::new()
        .validate_all(&built.wasm)
        .unwrap();
    wasmparser::Validator::new()
        .validate_all(&built.wasm_aot)
        .unwrap();
    assert!(built.needs.contains(&"bus".to_owned()), "{:?}", built.needs);
    let manifest = Manifest::parse(&built.manifest).unwrap();
    assert_eq!(manifest.allow, ["bus"]);
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.io_mut().i2c_in = vec![0x12, 0x34];
    module.step(10).unwrap();

    let out = |module: &McuModule, label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        module.outputs()[i]
    };
    assert_eq!(out(&module, "sensor.a"), Word::float(3.25));
    // Data segment (100.0 as f32) plus the counter set by `init` (10) and one step.
    assert_eq!(out(&module, "sensor.b"), Word::float(111.0));
    assert_eq!(out(&module, "sensor.raw"), Word::int(0x1234));

    let calls = module.io_mut().bus_calls.clone();
    // Claims in parameter order, the lock, then the step's read into the window.
    assert_eq!(calls[0], [0, 2, 118, 0, 0]);
    assert_eq!(calls[1], [0, 1, 21, 0, 0]);
    assert_eq!(calls[2], [0, 1, 22, 0, 0]);
    assert_eq!(calls[3], [1, 0, 0, 0, 0]);
    let read = calls[4];
    assert_eq!((read[0], read[1], read[3]), (22, 118, 2));
    assert!(
        read[2] >= 128 + 16,
        "pointer moved into the window: {read:?}"
    );

    module.step(10).unwrap();
    assert_eq!(out(&module, "sensor.b"), Word::float(112.0));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn two_instances_keep_their_own_state() {
    let root = temp_root("driver_module_two");
    let (lib, project) = setup(
        &root,
        "[[block]]\nid = \"s1\"\ntype = \"drv\"\noffset = 1.0\n\n[[block]]\nid = \"s2\"\ntype = \"drv\"\noffset = 2.0\naddress = 119\nsda = 21\nscl = 22\n",
    );
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    module.step(10).unwrap();
    let out = |label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        module.outputs()[i]
    };
    assert_eq!(out("s1.a"), Word::float(4.0));
    assert_eq!(out("s2.a"), Word::float(5.0));
    // `init` saw the parameter: 100 + 10 + offset + two steps.
    assert_eq!(out("s1.b"), Word::float(113.0));
    assert_eq!(out("s2.b"), Word::float(114.0));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_driver_with_a_table_is_refused_with_its_block() {
    let root = temp_root("driver_module_bad");
    let (lib, project) = setup(&root, "[[block]]\nid = \"sensor\"\ntype = \"drv\"\n");
    std::fs::write(
        root.join("lib/drv/block.wasm"),
        wat::parse_str(
            r#"(module (table 1 funcref) (type $t (func))
                 (func (export "step") (param i32) (call_indirect (type $t) (i32.const 0))))"#,
        )
        .unwrap(),
    )
    .unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let err = program.wasm_module(1).err().unwrap().to_string();
    assert!(
        err.contains("sensor") && err.contains("call_indirect"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn spi_and_onewire_calls_reach_the_master() {
    let root = temp_root("driver_module_spi");
    let (lib, project) = setup(&root, "[[block]]\nid = \"sensor\"\ntype = \"drv\"\n");
    std::fs::write(
        root.join("lib/drv/block.wasm"),
        wat::parse_str(
            r#"(module
              (import "bus" "spi_open" (func $so (param i32 i32 i32 i32) (result i32)))
              (import "bus" "spi_transfer" (func $st (param i32 i32 i32 i32) (result i32)))
              (import "bus" "ow_reset" (func $or (param i32) (result i32)))
              (import "bus" "ow_write" (func $ow (param i32 i32 i32) (result i32)))
              (import "bus" "ow_read" (func $orr (param i32 i32 i32) (result i32)))
              (import "bus" "ow_read_bit" (func $orb (param i32) (result i32)))
              (import "bus" "ow_write_bit" (func $owb (param i32 i32) (result i32)))
              (import "bus" "pulse_read" (func $pr (param i32 i32 i32 i32) (result i32)))
              (memory 1)
              (global i32 (i32.const 256))
              (export "__heap_base" (global 0))
              (func (export "step") (param i32)
                (drop (call $so (i32.const 21) (i32.const 22) (i32.const -1) (i32.const 1000000)))
                (drop (call $st (i32.const -1) (i32.const 32) (i32.const 4) (i32.const 3)))
                (drop (call $or (i32.const 21)))
                (drop (call $ow (i32.const 21) (i32.const 40) (i32.const 2)))
                (drop (call $orr (i32.const 21) (i32.const 48) (i32.const 9)))
                (drop (call $orb (i32.const 21)))
                (drop (call $owb (i32.const 21) (i32.const 1)))
                (drop (call $pr (i32.const 21) (i32.const 1100) (i32.const 64) (i32.const 84)))
                ;; pin 4 is not claimed by this block: refused before the master
                (drop (call $or (i32.const 4)))))"#,
        )
        .unwrap(),
    )
    .unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    wasmparser::Validator::new()
        .validate_all(&built.wasm_aot)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let calls: Vec<[i32; 5]> = module
        .io_mut()
        .bus_calls
        .iter()
        .copied()
        .filter(|c| c[0] >= 50)
        .collect();
    // Pointers move into the window by the same base.
    let base = calls[1][2] - 32;
    assert!(base > 0);
    assert_eq!(
        calls,
        [
            [50, 21, 22, -1, 1_000_000],
            [51, -1, base + 32, 4, 3],
            [60, 21, 0, 0, 0],
            [61, 21, base + 40, 2, 0],
            [62, 21, base + 48, 9, 0],
            [63, 21, 0, 0, 0],
            [64, 21, 1, 0, 0],
            [65, 21, 1100, base + 64, 84],
        ]
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Asks `crab.config` for the length, copies the bytes to the window and outputs the length
/// and the sum of the bytes; a second copy with a window-sized `cap` and a bad `ptr` must be
/// ignored.
const CONFIG_DRIVER: &str = r#"(module
  (import "crab" "output_f" (func $out (param i32 f32)))
  (import "crab" "config" (func $cfg (param i32 i32) (result i32)))
  (memory 1)
  (global $hb i32 (i32.const 512))
  (export "__heap_base" (global $hb))
  (func (export "step") (param i32)
    (local $len i32) (local $i i32) (local $sum i32)
    (local.set $len (call $cfg (i32.const 0) (i32.const 0)))
    (drop (call $cfg (i32.const 100) (i32.const 400)))
    ;; out of the window: nothing is copied, the length is still returned
    (drop (call $cfg (i32.const 500) (i32.const 400)))
    (block $done (loop $l
      (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
      (local.set $sum (i32.add (local.get $sum) (i32.load8_u (i32.add (i32.const 100) (local.get $i)))))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $l)))
    (call $out (i32.const 0) (f32.convert_i32_u (local.get $len)))
    (call $out (i32.const 1) (f32.convert_i32_u (local.get $sum)))))"#;

#[test]
fn crab_config_reaches_the_driver_per_instance() {
    let root = temp_root("driver_module_config");
    let (lib, project) = setup(
        &root,
        "[[block]]\nid = \"with\"\ntype = \"drv\"\n\n[[block]]\nid = \"without\"\ntype = \"drv\"\n",
    );
    std::fs::write(
        root.join("lib/drv/block.wasm"),
        wat::parse_str(CONFIG_DRIVER).unwrap(),
    )
    .unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let mut configs = std::collections::BTreeMap::new();
    configs.insert("with".to_owned(), vec![1u8, 2, 3, 250]);
    let built = program.wasm_module_configured(1, true, &configs).unwrap();
    wasmparser::Validator::new()
        .validate_all(&built.wasm)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let out = |label: &str| {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        module.outputs()[i]
    };
    assert_eq!(out("with.a"), Word::float(4.0));
    assert_eq!(out("with.b"), Word::float(256.0));
    assert_eq!(out("without.a"), Word::float(0.0));
    assert_eq!(out("without.b"), Word::float(0.0));

    // A configuration over the limit is refused with the block.
    configs.insert(
        "with".to_owned(),
        vec![0u8; crab_codegen::MAX_BLOCK_CONFIG + 1],
    );
    let err = program
        .wasm_module_configured(1, true, &configs)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("with") && err.contains("конфигурация"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A block without pin parameters next to one that claims pin 26: `gpio_write(26, 1)` returns
/// -1 (not claimed) and never reaches the master, though the module as a whole claims pin 26.
#[test]
fn a_block_cannot_drive_the_pin_of_its_neighbour() {
    let root = temp_root("driver_module_claims");
    let (_, _) = setup(&root, "");
    let lib_dir = root.join("lib");
    write(
        &lib_dir.join("owner/block.toml"),
        "[block]\ntype = \"owner\"\nname = \"Владелец\"\ngroup = \"Тест\"\n\n\
         [[param]]\nname = \"pin\"\ntype = \"pin\"\nmode = \"out\"\ndefault = 26\n",
    );
    std::fs::write(
        lib_dir.join("owner/block.wasm"),
        wat::parse_str(
            r#"(module (import "bus" "gpio_mode" (func $m (param i32 i32) (result i32)))
                 (func (export "step") (param i32)))"#,
        )
        .unwrap(),
    )
    .unwrap();
    write(
        &lib_dir.join("rogue/block.toml"),
        "[block]\ntype = \"rogue\"\nname = \"Чужой\"\ngroup = \"Тест\"\n\n\
         [[output]]\nname = \"r\"\ntype = \"int\"\n",
    );
    std::fs::write(
        lib_dir.join("rogue/block.wasm"),
        wat::parse_str(
            r#"(module
                 (import "bus" "gpio_write" (func $w (param i32 i32) (result i32)))
                 (import "crab" "output_i" (func $o (param i32 i32)))
                 (func (export "step") (param i32)
                   (call $o (i32.const 0) (call $w (i32.const 26) (i32.const 1)))))"#,
        )
        .unwrap(),
    )
    .unwrap();
    let (lib, errors) = Library::load(&lib_dir).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    write(
        &root.join("project/logic.toml"),
        "[[block]]\nid = \"o\"\ntype = \"owner\"\n\n[[block]]\nid = \"x\"\ntype = \"rogue\"\n",
    );
    let project = Project::load(root.join("project")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    module.step(10).unwrap();
    let i = built.watched.iter().position(|l| l == "x.r").unwrap();
    assert_eq!(module.outputs()[i], Word::int(-1));
    let calls = module.io_mut().bus_calls.clone();
    assert!(calls.contains(&[0, 1, 26, 0, 0]), "{calls:?}");
    assert!(!calls.iter().any(|c| c[0] == 12), "{calls:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Two copies of a victim around a block that stores all over the memory (below and past its
/// window, with a huge static offset, with `memory.fill`): the victims keep their data.
#[test]
fn a_block_cannot_write_into_its_neighbours_memory() {
    let root = temp_root("driver_module_isolation");
    let (_, _) = setup(&root, "");
    let lib_dir = root.join("lib");
    write(
        &lib_dir.join("victim/block.toml"),
        "[block]\ntype = \"victim\"\nname = \"Жертва\"\ngroup = \"Тест\"\n\n\
         [[output]]\nname = \"v\"\ntype = \"int\"\n",
    );
    std::fs::write(
        lib_dir.join("victim/block.wasm"),
        wat::parse_str(
            r#"(module (import "crab" "output_i" (func $o (param i32 i32)))
                 (memory 1) (global $hb i32 (i32.const 64)) (export "__heap_base" (global $hb))
                 (data (i32.const 0) "\2a\00\00\00")
                 (func (export "step") (param i32) (call $o (i32.const 0) (i32.load (i32.const 0)))))"#,
        )
        .unwrap(),
    )
    .unwrap();
    write(
        &lib_dir.join("evil/block.toml"),
        "[block]\ntype = \"evil\"\nname = \"Злой\"\ngroup = \"Тест\"\n",
    );
    std::fs::write(
        lib_dir.join("evil/block.wasm"),
        wat::parse_str(
            r#"(module (memory 1) (global $hb i32 (i32.const 48)) (export "__heap_base" (global $hb))
                 (func (export "step") (param i32) (local $a i32)
                   (local.set $a (i32.const -4096))
                   (block $done (loop $l
                     (br_if $done (i32.ge_s (local.get $a) (i32.const 8192)))
                     (i32.store (local.get $a) (i32.const -1))
                     (i64.store offset=4 (local.get $a) (i64.const -1))
                     (local.set $a (i32.add (local.get $a) (i32.const 4)))
                     (br $l)))
                   (i32.store offset=4294967295 (i32.const 0) (i32.const -1))
                   (memory.fill (i32.const 40) (i32.const 255) (i32.const 4096))))"#,
        )
        .unwrap(),
    )
    .unwrap();
    let (lib, errors) = Library::load(&lib_dir).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    write(
        &root.join("project/logic.toml"),
        "[[block]]\nid = \"v1\"\ntype = \"victim\"\n\n[[block]]\nid = \"e\"\ntype = \"evil\"\n\n\
         [[block]]\nid = \"v2\"\ntype = \"victim\"\n",
    );
    let project = Project::load(root.join("project")).unwrap();
    let program = Program::build(&project, &lib).unwrap();
    let built = program.wasm_module_with(1, true).unwrap();
    wasmparser::Validator::new()
        .validate_all(&built.wasm)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    let mut module = McuModule::load(&built.wasm, &manifest, built.watched.len()).unwrap();
    for _ in 0..3 {
        module.step(10).unwrap();
    }
    for label in ["v1.v", "v2.v"] {
        let i = built.watched.iter().position(|l| l == label).unwrap();
        assert_eq!(module.outputs()[i], Word::int(42), "{label}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
