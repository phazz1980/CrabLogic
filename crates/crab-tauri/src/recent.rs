//! The project open at closing, opened again at the next start. Kept as `last_project` in
//! `editor.toml` of the settings folder, the key the egui editor uses; other keys stay as they are.

use std::fs;
use std::path::{Path, PathBuf};

const FILE: &str = "editor.toml";
const KEY: &str = "last_project";

/// The remembered project, if it still exists.
pub fn last_project() -> Option<PathBuf> {
    last_project_in(&crab_core::local::config_dir()?)
}

/// Remembers `path` as the project to open next time.
pub fn save_last_project(path: &Path) {
    if let Some(dir) = crab_core::local::config_dir() {
        save_last_project_in(&dir, path);
    }
}

fn read(dir: &Path) -> toml::Table {
    fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or_default()
}

fn last_project_in(dir: &Path) -> Option<PathBuf> {
    let path = PathBuf::from(read(dir).get(KEY)?.as_str()?);
    crab_core::project::is_project(&path).then_some(path)
}

fn save_last_project_in(dir: &Path, path: &Path) {
    // Not `canonicalize`: on Windows it adds the `\\?\` prefix.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut table = read(dir);
    table.insert(KEY.into(), toml::Value::String(path.display().to_string()));
    if fs::create_dir_all(dir).is_ok() {
        let _ = crab_core::fsutil::write_atomic(&dir.join(FILE), table.to_string().as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_project_and_keeps_other_settings() {
        let dir = std::env::temp_dir().join(format!("crab-recent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(FILE), "theme = \"dark\"\n").unwrap();
        assert_eq!(last_project_in(&dir), None);

        let pump = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump");
        save_last_project_in(&dir, &pump);
        assert!(last_project_in(&dir).is_some_and(|p| p.ends_with("pump")));
        assert_eq!(
            read(&dir).get("theme").and_then(|v| v.as_str()),
            Some("dark")
        );

        save_last_project_in(&dir, &dir.join("gone.crab"));
        assert_eq!(
            last_project_in(&dir),
            None,
            "a project that is gone is not opened"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
