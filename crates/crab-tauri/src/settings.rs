//! Editor and project settings for the Tauri shell (`editor.toml` and `project.toml`).

use std::fs;
use std::path::Path;

use crab_core::{Project, PERIODS_MS};
use serde::{Deserialize, Serialize};

const FILE: &str = "editor.toml";
const AUTOSAVE_KEY: &str = "autosave_minutes";
const WAMRC_KEY: &str = "wamrc_path";
const LANGUAGE_KEY: &str = "language";
const DEFAULT_LANGUAGE: &str = "ru";
const MAX_AUTOSAVE_MINUTES: u32 = 240;
const MAX_RETAIN_S: u32 = 86_400;

/// Default autosave period in minutes; 0 turns autosave off.
pub const DEFAULT_AUTOSAVE_MINUTES: u32 = 2;

/// Global editor preferences shared with the egui editor via `editor.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub autosave_minutes: u32,
    pub wamrc_path: String,
    pub language: String,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            autosave_minutes: DEFAULT_AUTOSAVE_MINUTES,
            wamrc_path: String::new(),
            language: DEFAULT_LANGUAGE.to_owned(),
        }
    }
}

/// Settings of the open project (`[board]`, `[project]`, `[retain]`, `[run]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub fqbn: String,
    pub model: Option<String>,
    pub port: Option<String>,
    pub host: Option<String>,
    pub password: String,
    pub retain_settle_s: u32,
    pub retain_period_s: u32,
    pub period_ms: u32,
}

/// Reads the editor settings from the user config folder.
pub fn load_editor_settings() -> EditorSettings {
    crab_core::local::config_dir()
        .map(|dir| load_in(&dir))
        .unwrap_or_default()
}

/// Saves the editor settings to the user config folder, keeping unrelated keys intact.
pub fn save_editor_settings(settings: &EditorSettings) -> Result<EditorSettings, String> {
    let dir = crab_core::local::config_dir()
        .ok_or_else(|| "Не найдена папка настроек пользователя".to_owned())?;
    save_in(&dir, settings)
}

fn read_table(dir: &Path) -> toml::Table {
    fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or_default()
}

fn load_in(dir: &Path) -> EditorSettings {
    let table = read_table(dir);
    let autosave_minutes = table
        .get(AUTOSAVE_KEY)
        .and_then(|v| v.as_integer())
        .and_then(|n| u32::try_from(n).ok())
        .map(|n| n.min(MAX_AUTOSAVE_MINUTES))
        .unwrap_or(DEFAULT_AUTOSAVE_MINUTES);
    let wamrc_path = table
        .get(WAMRC_KEY)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    let language = table
        .get(LANGUAGE_KEY)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_LANGUAGE)
        .to_owned();
    EditorSettings {
        autosave_minutes,
        wamrc_path,
        language,
    }
}

fn save_in(dir: &Path, settings: &EditorSettings) -> Result<EditorSettings, String> {
    let normalized = EditorSettings {
        autosave_minutes: settings.autosave_minutes.min(MAX_AUTOSAVE_MINUTES),
        wamrc_path: settings.wamrc_path.trim().to_owned(),
        language: {
            let lang = settings.language.trim();
            if lang.is_empty() {
                DEFAULT_LANGUAGE.to_owned()
            } else {
                lang.to_owned()
            }
        },
    };
    let mut table = read_table(dir);
    table.insert(
        AUTOSAVE_KEY.into(),
        toml::Value::Integer(i64::from(normalized.autosave_minutes)),
    );
    if normalized.wamrc_path.is_empty() {
        table.remove(WAMRC_KEY);
    } else {
        table.insert(
            WAMRC_KEY.into(),
            toml::Value::String(normalized.wamrc_path.clone()),
        );
    }
    table.insert(
        LANGUAGE_KEY.into(),
        toml::Value::String(normalized.language.clone()),
    );
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    crab_core::fsutil::write_atomic(&dir.join(FILE), table.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(normalized)
}

/// Extracts the editable settings of `project`.
pub fn project_settings(project: &Project) -> ProjectSettings {
    ProjectSettings {
        fqbn: project.config.board.fqbn.clone(),
        model: project.config.board.model.clone(),
        port: project.config.board.port.clone(),
        host: project.config.board.host.clone(),
        password: project.config.project.password.clone(),
        retain_settle_s: project.config.retain.settle_s,
        retain_period_s: project.config.retain.period_s,
        period_ms: project.config.run.period_ms,
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Validates and writes `next` into `project.config`.
pub fn apply_project_settings(project: &mut Project, next: &ProjectSettings) -> Result<(), String> {
    let fqbn = next.fqbn.trim();
    if fqbn.is_empty() || fqbn.split(':').count() < 3 {
        return Err(format!(
            "неверное имя платы «{fqbn}»: ожидается вид пакет:архитектура:плата"
        ));
    }
    if !PERIODS_MS.contains(&next.period_ms) {
        return Err(format!(
            "неверный период цикла {} мс: допустимо {:?}",
            next.period_ms, PERIODS_MS
        ));
    }
    project.config.board.fqbn = fqbn.to_owned();
    project.config.board.model = non_empty(next.model.as_deref());
    project.config.board.port = non_empty(next.port.as_deref());
    project.config.board.host = non_empty(next.host.as_deref());
    project.config.project.password = next.password.clone();
    project.config.retain.settle_s = next.retain_settle_s.min(MAX_RETAIN_S);
    project.config.retain.period_s = next.retain_period_s.min(MAX_RETAIN_S);
    project.config.run.period_ms = next.period_ms;
    Ok(())
}

/// Registers this executable as the handler for `.crab`, `.crabblocks` and `.crabboard` in Explorer.
#[cfg(windows)]
pub fn register_file_assoc() -> Result<(), String> {
    use crab_core::project::PROJECT_EXT;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const PROG_ID: &str = "CrabLogic.Project";
    const BLOCK_PROG_ID: &str = "CrabLogic.BlockPack";
    const BLOCK_EXT: &str = crab_core::pack::EXTENSION;
    const BOARD_PROG_ID: &str = "CrabLogic.Board";
    const BOARD_EXT: &str = crab_core::boardfile::EXTENSION;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.display();
    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(r"Software\Classes", winreg::enums::KEY_ALL_ACCESS)
        .map_err(|e| e.to_string())?;
    let set = |path: &str, value: &str| -> std::io::Result<()> {
        let (key, _) = classes.create_subkey(path)?;
        key.set_value("", &value)
    };
    let class = |ext: &str, prog_id: &str, title: &str| -> std::io::Result<()> {
        set(&format!(".{ext}"), prog_id)?;
        set(prog_id, title)?;
        set(&format!(r"{prog_id}\DefaultIcon"), &format!("\"{exe}\",0"))?;
        set(
            &format!(r"{prog_id}\shell\open\command"),
            &format!("\"{exe}\" \"%1\""),
        )
    };
    class(PROJECT_EXT, PROG_ID, "Проект CrabLogic")
        .and_then(|()| class(BLOCK_EXT, BLOCK_PROG_ID, "Набор блоков CrabLogic"))
        .and_then(|()| class(BOARD_EXT, BOARD_PROG_ID, "Плата CrabLogic"))
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn register_file_assoc() -> Result<(), String> {
    Err("Регистрация ассоциаций доступна только на Windows".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_settings_round_trip_keeps_other_keys() {
        let dir = std::env::temp_dir().join(format!("crab-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            "theme = \"dark\"\nlast_project = \"C:\\\\pump.crab\"\n",
        )
        .unwrap();

        let initial = load_in(&dir);
        assert_eq!(initial, EditorSettings::default());

        let saved = save_in(
            &dir,
            &EditorSettings {
                autosave_minutes: 999,
                wamrc_path: "  C:\\tools\\wamrc.exe ".to_owned(),
                language: "en".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(saved.autosave_minutes, MAX_AUTOSAVE_MINUTES);
        assert_eq!(saved.wamrc_path, r"C:\tools\wamrc.exe");
        assert_eq!(saved.language, "en");
        assert_eq!(load_in(&dir), saved);

        let table = read_table(&dir);
        assert_eq!(table.get("theme").and_then(|v| v.as_str()), Some("dark"));
        assert_eq!(
            table.get("last_project").and_then(|v| v.as_str()),
            Some("C:\\pump.crab")
        );

        let cleared = save_in(
            &dir,
            &EditorSettings {
                autosave_minutes: 0,
                wamrc_path: "   ".to_owned(),
                language: String::new(),
            },
        )
        .unwrap();
        assert_eq!(cleared.language, "ru");
        assert!(read_table(&dir).get(WAMRC_KEY).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_settings_validates_and_applies() {
        let pump = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump");
        let mut project = Project::load(&pump).unwrap();
        let mut next = project_settings(&project);

        next.fqbn = "bad-fqbn".to_owned();
        assert!(apply_project_settings(&mut project, &next).is_err());

        next.fqbn = "esp32:esp32:esp32c3".to_owned();
        next.period_ms = 3;
        assert!(apply_project_settings(&mut project, &next).is_err());

        next.period_ms = 2;
        next.model = Some("  esp32c3_supermini ".to_owned());
        next.port = Some("  ".to_owned());
        next.host = Some(" 192.168.1.10 ".to_owned());
        next.password = "secret".to_owned();
        next.retain_settle_s = 100_000;
        next.retain_period_s = 120;
        apply_project_settings(&mut project, &next).unwrap();

        assert_eq!(project.config.board.fqbn, "esp32:esp32:esp32c3");
        assert_eq!(
            project.config.board.model.as_deref(),
            Some("esp32c3_supermini")
        );
        assert_eq!(project.config.board.port, None);
        assert_eq!(project.config.board.host.as_deref(), Some("192.168.1.10"));
        assert_eq!(project.config.project.password, "secret");
        assert_eq!(project.config.retain.settle_s, MAX_RETAIN_S);
        assert_eq!(project.config.retain.period_s, 120);
        assert_eq!(project.config.run.period_ms, 2);
    }
}
