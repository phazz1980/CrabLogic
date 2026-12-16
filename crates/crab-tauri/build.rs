use std::fs;
use std::path::Path;

/// Placeholder page used while the frontend is not built yet.
const PLACEHOLDER: &str = "<!doctype html>\n<html lang=\"ru\">\n<head><meta charset=\"utf-8\"><title>CrabLogic</title></head>\n<body><p>Интерфейс ещё не собран: выполните npm run build в папке ui.</p></body>\n</html>\n";

fn main() {
    let custom_protocol = std::env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_some();
    let custom_frontend_dist =
        std::env::var("TAURI_CONFIG").is_ok_and(|cfg| cfg.contains("frontendDist"));
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    println!("cargo:rerun-if-env-changed=CRAB_RELEASE");
    let build_time = if std::env::var_os("CRAB_RELEASE").is_some() {
        String::new()
    } else {
        chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
    };
    println!("cargo:rustc-env=CRAB_BUILD_TIME={build_time}");

    // tauri_build checks that `build.frontendDist` exists and holds an index.html. The UI is built
    // separately (npm in ../../ui), so a fresh checkout would fail in dev builds; write a placeholder
    // there, but refuse a missing or placeholder frontend when `custom-protocol` embeds it.
    let index = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist/index.html");
    println!("cargo:rerun-if-changed={}", index.display());
    if !custom_frontend_dist {
        if custom_protocol {
            let html = fs::read_to_string(&index).unwrap_or_default();
            if html.trim().is_empty()
                || html == PLACEHOLDER
                || html.contains("Интерфейс ещё не собран")
            {
                panic!(
                    "ui/dist/index.html не собран (отсутствует или содержит заглушку) — выполните `npm --prefix ui run build` перед сборкой с `--features custom-protocol`"
                );
            }
        } else if !index.exists() {
            let dist = index.parent().expect("ui/dist has a parent");
            fs::create_dir_all(dist).expect("create ui/dist for the placeholder page");
            fs::write(&index, PLACEHOLDER).expect("write placeholder index.html");
        }
    }
    tauri_build::build();
}
