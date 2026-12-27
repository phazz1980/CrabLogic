//! Board build only: ESP-IDF link arguments and the built-in test modules
//! (`modules/*.wat` → `.wasm` for the interpreter and `.aot` for XIP).

use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// ESP32-C3 and ESP32-C6 can share the RV32IMC subset, soft float and no atomics;
/// `--xip` makes the image runnable from flash.
const WAMRC_C3: &[&str] = &[
    "--target=riscv32",
    "--target-abi=ilp32",
    "--cpu=generic-rv32",
    "--cpu-features=+m,+c,-a,-f,-d",
    "--xip",
    "--disable-simd",
    "--disable-ref-types",
    "--bounds-checks=1",
];

fn main() {
    println!(
        "cargo:rustc-check-cfg=cfg(chip, values(\"esp32\", \"esp32c3\", \"esp32c6\", \"esp32s3\"))"
    );
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(zigbee_sensor_probe)");
    println!("cargo:rerun-if-env-changed=CRAB_ZIGBEE_SENSOR_PROBE");
    println!("cargo:rerun-if-env-changed=CRAB_C6_INTERP_ONLY");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("espidf") {
        return;
    }
    let target = env::var("TARGET").unwrap();
    match target.as_str() {
        "riscv32imc-esp-espidf" => println!("cargo:rustc-cfg=chip=\"esp32c3\""),
        "riscv32imac-esp-espidf" => println!("cargo:rustc-cfg=chip=\"esp32c6\""),
        "xtensa-esp32-espidf" => println!("cargo:rustc-cfg=chip=\"esp32\""),
        "xtensa-esp32s3-espidf" => println!("cargo:rustc-cfg=chip=\"esp32s3\""),
        _ => panic!("unsupported target: {target}"),
    }
    if target == "riscv32imac-esp-espidf"
        && env::var("CRAB_ZIGBEE_SENSOR_PROBE").as_deref() == Ok("1")
    {
        println!("cargo:rustc-cfg=zigbee_sensor_probe");
    }
    embuild::espidf::sysenv::output();

    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    device_page(&root, &out);
    println!("cargo:rerun-if-env-changed=CRAB_WAMRC");
    let wamrc = env::var("CRAB_WAMRC")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join(".deps/wamrc/wamrc.exe"));
    let c6_aot = env::var_os("CARGO_FEATURE_C6_AOT").is_some();
    if target == "riscv32imac-esp-espidf" && c6_aot {
        assert_ne!(
            env::var("CRAB_C6_INTERP_ONLY").as_deref(),
            Ok("1"),
            "c6-aot requires WAMR AOT"
        );
    }
    let build_aot = target != "riscv32imac-esp-espidf" || c6_aot;
    if build_aot && !wamrc.exists() {
        panic!(
            "не найден wamrc ({}): положите его в .deps/wamrc или задайте CRAB_WAMRC (см. README)",
            wamrc.display()
        );
    }

    let modules = root.join("modules");
    println!("cargo:rerun-if-changed={}", modules.display());
    for entry in fs::read_dir(&modules).expect("modules/") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("wat") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let wasm = wat::parse_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let wasm_path = out.join(format!("{name}.wasm"));
        fs::write(&wasm_path, wasm).unwrap();
        if build_aot {
            aot(&wamrc, &wasm_path, &out.join(format!("{name}.aot")));
        }
    }
}

/// The web page of the device: assembles the CrabDashbord runtime (`core.css`, `core.js`,
/// `widgets.js`) and `esp32_page.js` and gzip-compresses it into `OUT_DIR/device_page.html.gz`.
fn device_page(root: &Path, out: &Path) {
    let css = root.join("../../crates/crab-web/src/dashbord/src/core.css");
    let core = root.join("../../crates/crab-web/src/dashbord/src/core.js");
    let widgets = root.join("../../crates/crab-web/src/dashbord/src/widgets.js");
    let adapter = root.join("../../crates/crab-blocks/src/esp32_page.js");
    for p in [&css, &core, &widgets, &adapter] {
        println!("cargo:rerun-if-changed={}", p.display());
    }
    let read = |p: &Path| fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let html = format!(
        "<!DOCTYPE html><html lang=\"ru\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>CrabLogic</title><style>{}\
         .cl-swbtn,.cl-swknob{{transition-duration:30ms}}\
         html,body{{margin:0;min-height:100%;background:#f3f4f5}}\
         </style></head><body><div id=\"root\"></div>\
         <script>{}\n{}\n{}</script></body></html>",
        read(&css),
        read(&core),
        read(&widgets),
        read(&adapter)
    );
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    enc.write_all(html.as_bytes()).unwrap();
    let gz = enc.finish().unwrap();
    fs::write(out.join("device_page.html.gz"), gz).unwrap();
}

fn aot(wamrc: &Path, wasm: &Path, aot: &Path) {
    let run = Command::new(wamrc)
        .args(WAMRC_C3)
        .arg("-o")
        .arg(aot)
        .arg(wasm)
        .output()
        .unwrap_or_else(|e| panic!("wamrc не запущен: {e}"));
    if !run.status.success() {
        panic!(
            "wamrc: {}\n{}{}",
            wasm.display(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
