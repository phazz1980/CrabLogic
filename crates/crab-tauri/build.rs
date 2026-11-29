use std::fs;
use std::path::Path;

/// Placeholder page used while the frontend is not built yet.
const PLACEHOLDER: &str = "<!doctype html>\n<html lang=\"ru\">\n<head><meta charset=\"utf-8\"><title>CrabLogic</title></head>\n<body><p>Интерфейс ещё не собран: выполните npm run build в папке ui.</p></body>\n</html>\n";

fn main() {
    // tauri_build checks that `build.frontendDist` exists and holds an index.html. The UI is built
    // separately (npm in ../../ui), so a fresh checkout would fail here; write a placeholder then.
    let index = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist/index.html");
    if !index.exists() {
        let dist = index.parent().expect("ui/dist has a parent");
        fs::create_dir_all(dist).expect("create ui/dist for the placeholder page");
        fs::write(&index, PLACEHOLDER).expect("write placeholder index.html");
    }
    tauri_build::build();
}
