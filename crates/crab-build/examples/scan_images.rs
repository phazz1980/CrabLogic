//! Compile the scan fixtures through the editor's C6 image selection and cache.
//! Offline only. No serial port, board or project is opened.

use crab_build::mcu_module::{self as mm, MasterInfo};
use std::{error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected fixture directory")?,
    );
    let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../firmware/master-rs/.deps/wamrc/wamrc.exe");
    let info = MasterInfo {
        caps: vec!["esp32c6".into(), "aot".into()],
        ..Default::default()
    };
    for case in ["empty", "gen", "gen_ctud", "tune64", "dynamic64"] {
        for mode in ["plain", "watch"] {
            if matches!(case, "tune64" | "dynamic64")
                && (mode == "plain" || !root.join(case).exists())
            {
                continue;
            }
            let dir = root.join(case).join(mode);
            let wasm = fs::read(dir.join("module.wasm"))?;
            let input = fs::read(dir.join("module.wasm_aot"))?;
            let memory = mm::module_memory(&wasm).ok_or("missing crab.mem")?;
            let image =
                mm::module_image(&info, &input, &root.join("cache"), &mut |_| Ok(exe.clone()))?;
            if !image.aot {
                return Err(image
                    .warning
                    .unwrap_or_else(|| "AOT unavailable".into())
                    .into());
            }
            fs::write(dir.join("module.aot"), &image.bytes)?;
            fs::write(dir.join("memory.txt"), memory.to_string())?;
            println!(
                "{case}/{mode} mem={memory} wasm={:08x} aot={:08x}",
                mm::crc32(&wasm),
                mm::crc32(&image.bytes)
            );
        }
    }
    Ok(())
}
