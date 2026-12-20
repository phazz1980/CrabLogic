//! The «Новый проект» window of the Tauri shell: the choices it offers (folder, default name,
//! controllers, boards, examples) and the creation of a new project file from them.
//!
//! An empty project is built the way the egui editor builds one (`create_project` in
//! `crab-editor/src/app/project.rs`); an example is loaded, given the new name and board and saved
//! as a `.crab` file, the example folder itself is never written.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDateTime};
use crab_core::pins::{BoardModel, BOARD_MODELS};
use crab_core::project::{BoardConfig, ProjectConfig, ProjectInfo, PROJECT_EXT, PROJECT_FILE};
use crab_core::{Library, Project};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::state::{AppState, Status};

/// Board of a project that names none.
const DEFAULT_FQBN: &str = "esp32:esp32:esp32";

/// Name of a new project when the user gives none: «Проект ДД.ММ».
const DEFAULT_NAME: &str = "Проект";

/// Characters Windows does not allow in file names; they become `_`.
const FORBIDDEN: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Controllers of the window: FQBN, name, hint, and whether it is one of the three main ones.
/// The list follows `crab-editor/src/boardcfg.rs`.
const CONTROLLERS: &[(&str, &str, &str, bool)] = &[
    (
        "esp32:esp32:esp32",
        "ESP32",
        "Основной контроллер, Wi-Fi и Bluetooth",
        true,
    ),
    (
        "esp32:esp32:esp32c3",
        "ESP32-C3",
        "Недорогой, мало памяти при Wi-Fi",
        true,
    ),
    (
        "esp32:esp32:esp32s3",
        "ESP32-S3",
        "Много памяти, дисплеи",
        true,
    ),
    (
        "esp32:esp32:esp32c6",
        "ESP32-C6",
        "Wi-Fi 6, IEEE 802.15.4",
        true,
    ),
    ("esp32:esp32:esp32s2", "ESP32-S2 Dev Module", "", false),
    (
        "esp32:esp32:esp32doit-devkit-v1",
        "DOIT ESP32 DEVKIT V1",
        "",
        false,
    ),
    ("esp32:esp32:nodemcu-32s", "NodeMCU-32S", "", false),
    ("esp32:esp32:lolin32", "WEMOS LOLIN32", "", false),
];

/// Everything the window shows, as the front end gets it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewProjectOptions {
    /// Folder of new projects (`Documents/CrabLogic`).
    pub folder: String,
    /// Name that is used when the user gives none, e.g. `Проект 28.11`.
    pub default_name: String,
    pub controllers: Vec<ControllerItem>,
    /// Built-in board models first, then the user boards.
    pub boards: Vec<BoardItem>,
    pub examples: Vec<ExampleItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControllerItem {
    pub fqbn: String,
    pub name: String,
    /// Short Russian hint; empty for the other controllers.
    pub hint: String,
    /// One of the three main controllers, shown big.
    pub main: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardItem {
    /// Value for `board` in [`CreateArgs`].
    pub id: String,
    pub name: String,
    pub fqbn: String,
    /// The board is a user board (from the user library), not a built-in model.
    pub user: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExampleItem {
    pub category: String,
    /// Name of the example folder; value for `example` in [`CreateArgs`].
    pub id: String,
    pub name: String,
    pub description: String,
}

/// Arguments of `create_project` from the front end. Absent fields take the window defaults.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CreateArgs {
    /// Name of the project; empty means the default name.
    pub name: Option<String>,
    /// Folder of the project; empty means the default folder.
    pub folder: Option<String>,
    /// FQBN of the controller, e.g. `esp32:esp32:esp32c3`; ESP32 when absent. Ignored when `board`
    /// is given.
    pub fqbn: Option<String>,
    /// Id of a built-in board model or of a user board; it sets the FQBN too.
    pub board: Option<String>,
    /// Id of an example folder to copy instead of an empty project.
    pub example: Option<String>,
    pub description: Option<String>,
    /// Network address of the board; makes the upload go over the network.
    pub host: Option<String>,
    /// Password of the project copy in the board; required with `host`.
    pub password: Option<String>,
    /// What to do when the file already exists; without it the answer asks the user.
    pub on_exists: Option<OnExists>,
}

/// Answer to an existing project file, chosen by the user in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnExists {
    /// Open the existing project.
    Open,
    /// Create the project under the suggested name.
    Suggested,
}

/// Result of `create_project`.
#[derive(Debug, Clone, PartialEq)]
pub enum CreateOutcome {
    /// The file exists and no answer was given; `suggested` is a free name for the project.
    Exists { path: String, suggested: String },
    /// The project is created (or the existing one opened) and is the open project.
    Created(Status),
}

impl CreateOutcome {
    /// The answer for the front end: `{"exists": true, "path", "suggested"}`, or the state of the
    /// open project with `"exists": false` added.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Exists { path, suggested } => {
                json!({"exists": true, "path": path, "suggested": suggested})
            }
            Self::Created(status) => {
                let mut value = serde_json::to_value(status).unwrap_or(Value::Null);
                if let Value::Object(map) = &mut value {
                    map.insert("exists".to_owned(), json!(false));
                }
                value
            }
        }
    }
}

/// Current local date and time; the commands pass it to the functions below.
pub fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

/// The choices of the window for the library `lib`, with the default name at `now`.
pub fn options(lib: &Library, now: NaiveDateTime) -> NewProjectOptions {
    let folder = default_projects_dir().unwrap_or_default();
    options_in(lib, now, &folder, &examples_dir())
}

/// Choices for a browser/server session using an explicit examples directory and no server path.
pub fn options_for_examples(
    lib: &Library,
    examples: &Path,
    now: NaiveDateTime,
) -> NewProjectOptions {
    let mut opts = options_in(lib, now, Path::new(""), examples);
    opts.folder = "Демо (в памяти)".to_owned();
    opts.default_name = format!("{DEFAULT_NAME} {}", now.format("%d.%m"));
    opts
}

/// Lists the examples found in `examples`.
pub fn examples_in(examples: &Path) -> Vec<ExampleItem> {
    examples_list(examples)
}

/// Loads an example by folder `id` into memory without writing anything to disk.
pub fn load_example(examples: &Path, id: &str) -> Result<Project, String> {
    let dir = example_dir(examples, id)?;
    let mut project = Project::load(&dir).map_err(|e| format!("Не удалось открыть пример: {e}"))?;
    project.config.board.port = None;
    project.path = PathBuf::from(format!("{id}.{PROJECT_EXT}"));
    Ok(project)
}

/// Creates a fresh on-disk copy in the projects folder, preserving the example's board.
pub fn open_example_copy(state: &mut AppState, lib: &Library, id: &str) -> Result<Status, String> {
    let folder = default_projects_dir().ok_or("Не найдена папка проектов")?;
    open_example_copy_at(state, lib, id, &examples_dir(), &folder)
}

fn open_example_copy_at(
    state: &mut AppState,
    lib: &Library,
    id: &str,
    examples: &Path,
    folder: &Path,
) -> Result<Status, String> {
    state.check_editable()?;
    let mut project = load_example(examples, id)?;
    let display = examples_list(examples)
        .into_iter()
        .find(|entry| entry.id == id)
        .map_or_else(|| project.config.project.name.clone(), |entry| entry.name);
    let stem = file_stem(&display);
    let name = if is_free(folder, &stem) {
        stem
    } else {
        free_name(folder, &stem, now())
    };
    let path = folder.join(file_name(&name));
    project.path = path.clone();
    project.config.project.name = name;
    // A sample must never silently select the author's physical board or network target.
    project.config.board.host = None;
    fs::create_dir_all(folder)
        .map_err(|e| format!("Не удалось создать папку «{}»: {e}", folder.display()))?;
    crab_pdf::save_project(&project, lib)
        .map_err(|e| format!("Не удалось сохранить копию примера: {e}"))?;
    state.open(&path)?;
    Ok(state.status())
}

/// Creates a new project purely in memory (for the browser demo server; never touches server disk).
pub fn create_in_memory(
    state: &mut AppState,
    lib: &Library,
    args: CreateArgs,
    examples: &Path,
) -> Result<CreateOutcome, String> {
    let (host, password) = network(args.host.as_deref(), args.password.as_deref())?;
    let board = board_choice(lib, args.board.as_deref(), args.fqbn.as_deref())?;
    let example = non_empty(args.example.as_deref())
        .map(|id| example_dir(examples, id))
        .transpose()?;
    let stem = match non_empty(args.name.as_deref()) {
        Some(name) => file_stem(name),
        None => format!("{DEFAULT_NAME} {}", now().format("%d.%m")),
    };
    let path = PathBuf::from(file_name(&stem));
    let mut project = match &example {
        Some(dir) => {
            let mut project =
                Project::load(dir).map_err(|e| format!("Не удалось открыть пример: {e}"))?;
            project.config.board.port = None;
            project
        }
        None => blank_project(&path, &stem),
    };
    project.path = path;
    project.config.project.name = stem;
    project.config.project.description = args.description.unwrap_or_default().trim().to_owned();
    project.config.project.password = password;
    project.config.board.host = host;
    if let Some(choice) = board {
        project.config.board.fqbn = choice.fqbn;
        project.config.board.model = choice.model;
    }
    state.open_project_obj(project)?;
    Ok(CreateOutcome::Created(state.status()))
}

fn options_in(
    lib: &Library,
    now: NaiveDateTime,
    folder: &Path,
    examples: &Path,
) -> NewProjectOptions {
    let controllers = CONTROLLERS
        .iter()
        .map(|&(fqbn, name, hint, main)| ControllerItem {
            fqbn: fqbn.to_owned(),
            name: name.to_owned(),
            hint: hint.to_owned(),
            main,
        })
        .collect();
    let built_in = BOARD_MODELS.iter().map(|m| BoardItem {
        id: m.id.to_owned(),
        name: m.name.to_owned(),
        fqbn: m.fqbn.to_owned(),
        user: false,
    });
    let user = lib.boards().iter().map(|b| BoardItem {
        id: b.def.info.id.clone(),
        name: b.def.info.name.clone(),
        fqbn: b.def.info.fqbn.clone(),
        user: true,
    });
    NewProjectOptions {
        folder: folder.display().to_string(),
        default_name: default_name(folder, now),
        controllers,
        boards: built_in.chain(user).collect(),
        examples: examples_list(examples),
    }
}

/// Name for a project without one: `Проект ДД.ММ`, then `Проект ДД.ММ ЧЧ-ММ`, then with a number.
pub fn default_name(folder: &Path, now: NaiveDateTime) -> String {
    free_name(folder, DEFAULT_NAME, now)
}

/// Free name for `name` in `folder`: `<name> ДД.ММ`, then `<name> ДД.ММ ЧЧ-ММ`, then
/// `<name> ДД.ММ ЧЧ-ММ 2`, `3`, and so on.
fn free_name(folder: &Path, name: &str, now: NaiveDateTime) -> String {
    let dated = format!("{} {}", file_stem(name), now.format("%d.%m"));
    if is_free(folder, &dated) {
        return dated;
    }
    let timed = format!("{dated} {}", now.format("%H-%M"));
    if is_free(folder, &timed) {
        return timed;
    }
    let mut number = 2;
    loop {
        let candidate = format!("{timed} {number}");
        if is_free(folder, &candidate) {
            return candidate;
        }
        number += 1;
    }
}

fn is_free(folder: &Path, stem: &str) -> bool {
    !folder.join(file_name(stem)).exists()
}

/// File name of a project called `stem`.
fn file_name(stem: &str) -> String {
    format!("{stem}.{PROJECT_EXT}")
}

/// Name as a file name: surrounding spaces dropped, forbidden characters replaced by `_`.
fn file_stem(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if FORBIDDEN.contains(&c) { '_' } else { c })
        .collect()
}

/// Default folder of projects: `Documents/CrabLogic` (or the old `FLP_next` if it exists).
pub fn default_projects_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let home = PathBuf::from(home);
    let docs = home.join("Documents");
    let base = if docs.is_dir() { docs } else { home };
    let old = base.join("FLP_next");
    Some(if old.is_dir() {
        old
    } else {
        base.join("CrabLogic")
    })
}

/// The `examples` folder: the nearest one among the current folder and the program folder and
/// their parents, as the `library` folder is found. Falls back to `examples` in the current folder.
fn examples_dir() -> PathBuf {
    let starts = [
        std::env::current_dir().ok(),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf)),
    ];
    starts
        .into_iter()
        .flatten()
        .flat_map(|s| {
            s.ancestors()
                .map(|a| a.join("examples"))
                .collect::<Vec<_>>()
        })
        .find(|d| d.is_dir() && has_examples(d))
        .unwrap_or_else(|| PathBuf::from("examples"))
}

fn has_examples(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.path().join(PROJECT_FILE).is_file())
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ExampleCatalogEntry {
    name: Option<String>,
    category: Option<String>,
    order: u16,
    hidden: bool,
}

/// Only load valid, non-empty projects into the picker. Technical fixtures remain on disk.
fn examples_list(dir: &Path) -> Vec<ExampleItem> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let catalog: std::collections::BTreeMap<String, ExampleCatalogEntry> =
        toml::from_str(include_str!("../../../examples/catalog.toml"))
            .expect("bundled example catalog must be valid");
    let mut items: Vec<(u16, ExampleItem)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let id = path.file_name()?.to_str()?.to_owned();
            let metadata = catalog.get(&id);
            if metadata.is_some_and(|entry| entry.hidden) || !path.join(PROJECT_FILE).is_file() {
                return None;
            }
            let project = Project::load(&path).ok()?;
            if project.logic.blocks.is_empty() {
                return None;
            }
            let name = match metadata.and_then(|entry| entry.name.clone()) {
                Some(name) => name,
                None if project.config.project.name.trim().is_empty() => id.clone(),
                None => project.config.project.name,
            };
            let category = metadata
                .and_then(|entry| entry.category.clone())
                .unwrap_or_else(|| "Другие примеры".to_owned());
            Some((
                metadata.map_or(u16::MAX, |entry| entry.order),
                ExampleItem {
                    id,
                    name,
                    description: project.config.project.description,
                    category,
                },
            ))
        })
        .collect();
    items.sort_by(|(ao, a), (bo, b)| {
        ao.cmp(bo)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    items.into_iter().map(|(_, item)| item).collect()
}

/// Creates a project from `args` in the open state's folder rules (see [`CreateArgs`]) and opens
/// it. The new project is written with the block library `lib` (its user blocks and boards go
/// into the file).
pub fn create(
    state: &mut AppState,
    lib: &Library,
    args: CreateArgs,
) -> Result<CreateOutcome, String> {
    create_at(state, lib, args, &examples_dir(), now())
}

fn create_at(
    state: &mut AppState,
    lib: &Library,
    args: CreateArgs,
    examples: &Path,
    now: NaiveDateTime,
) -> Result<CreateOutcome, String> {
    let folder = match non_empty(args.folder.as_deref()) {
        Some(folder) => PathBuf::from(folder),
        None => default_projects_dir().ok_or("Не найдена папка проектов")?,
    };
    // Every check comes before anything is written.
    let (host, password) = network(args.host.as_deref(), args.password.as_deref())?;
    let board = board_choice(lib, args.board.as_deref(), args.fqbn.as_deref())?;
    let example = non_empty(args.example.as_deref())
        .map(|id| example_dir(examples, id))
        .transpose()?;
    let stem = match non_empty(args.name.as_deref()) {
        Some(name) => file_stem(name),
        None => default_name(&folder, now),
    };

    let (stem, path) = if is_free(&folder, &stem) {
        let path = folder.join(file_name(&stem));
        (stem, path)
    } else {
        match args.on_exists {
            None => {
                let path = folder.join(file_name(&stem));
                return Ok(CreateOutcome::Exists {
                    path: path.display().to_string(),
                    suggested: free_name(&folder, &stem, now),
                });
            }
            Some(OnExists::Open) => {
                let path = folder.join(file_name(&stem));
                state.open(&path)?;
                return Ok(CreateOutcome::Created(state.status()));
            }
            Some(OnExists::Suggested) => {
                let suggested = free_name(&folder, &stem, now);
                let path = folder.join(file_name(&suggested));
                (suggested, path)
            }
        }
    };

    let mut project = match &example {
        Some(dir) => {
            let mut project =
                Project::load(dir).map_err(|e| format!("Не удалось открыть пример: {e}"))?;
            // The serial port of the example author's computer means nothing here.
            project.config.board.port = None;
            project
        }
        None => blank_project(&path, &stem),
    };
    project.path = path.clone();
    project.config.project.name = stem;
    project.config.project.description = args.description.unwrap_or_default().trim().to_owned();
    project.config.project.password = password;
    project.config.board.host = host;
    if let Some(choice) = board {
        project.config.board.fqbn = choice.fqbn;
        project.config.board.model = choice.model;
    }

    fs::create_dir_all(&folder)
        .map_err(|e| format!("Не удалось создать папку «{}»: {e}", folder.display()))?;
    // A warning (the board picture could not be drawn) does not stop the save.
    crab_pdf::save_project(&project, lib)
        .map_err(|e| format!("Не удалось сохранить проект: {e}"))?;
    state.open(&path)?;
    Ok(CreateOutcome::Created(state.status()))
}

/// Project with the settings of a new empty project on ESP32.
fn blank_project(path: &Path, name: &str) -> Project {
    Project {
        path: path.to_owned(),
        config: ProjectConfig {
            project: ProjectInfo {
                name: name.to_owned(),
                description: String::new(),
                id: String::new(),
                password: String::new(),
                open_network: false,
                embed: true,
            },
            board: BoardConfig {
                fqbn: DEFAULT_FQBN.to_owned(),
                model: None,
                port: None,
                host: None,
                options: Default::default(),
            },
            uart: Vec::new(),
            retain: Default::default(),
            run: Default::default(),
            i2c: Default::default(),
            zigbee_device: Vec::new(),
        },
        logic: Default::default(),
        layout: Default::default(),
        panel: Default::default(),
        panel_layout: Default::default(),
        dashboard: None,
    }
}

/// Board the project takes: its FQBN and the model (built-in or user) on top of it.
struct BoardChoice {
    fqbn: String,
    model: Option<String>,
}

/// The board of the window: a model or user board by `board` id, else the FQBN `fqbn`. `None` when
/// neither is given (the project keeps its own board, or gets ESP32).
fn board_choice(
    lib: &Library,
    board: Option<&str>,
    fqbn: Option<&str>,
) -> Result<Option<BoardChoice>, String> {
    if let Some(id) = non_empty(board) {
        if let Some(model) = BoardModel::find(id) {
            return Ok(Some(BoardChoice {
                fqbn: model.fqbn.to_owned(),
                model: Some(id.to_owned()),
            }));
        }
        return match lib.boards().get(id) {
            Some(user) => Ok(Some(BoardChoice {
                fqbn: user.def.info.fqbn.clone(),
                model: Some(id.to_owned()),
            })),
            None => Err(format!("Неизвестная плата «{id}»")),
        };
    }
    let Some(fqbn) = non_empty(fqbn) else {
        return Ok(None);
    };
    if fqbn.split(':').count() < 3 {
        return Err(format!(
            "неверное имя платы «{fqbn}»: ожидается вид пакет:архитектура:плата"
        ));
    }
    Ok(Some(BoardChoice {
        fqbn: fqbn.to_owned(),
        model: None,
    }))
}

/// Network address and password of the project: both only when the upload goes over the network.
fn network(host: Option<&str>, password: Option<&str>) -> Result<(Option<String>, String), String> {
    let Some(host) = non_empty(host) else {
        return Ok((None, String::new()));
    };
    let password = password.unwrap_or("");
    if password.trim().is_empty() {
        return Err("Для заливки по сети нужен пароль".to_owned());
    }
    Ok((Some(host.to_owned()), password.to_owned()))
}

/// Folder of the example `id` in `examples`; the id must be a plain folder name.
fn example_dir(examples: &Path, id: &str) -> Result<PathBuf, String> {
    let plain = !id.contains(['/', '\\']) && id != "." && id != "..";
    let dir = examples.join(id);
    if plain && dir.join(PROJECT_FILE).is_file() {
        Ok(dir)
    } else {
        Err(format!("Пример «{id}» не найден"))
    }
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    /// Temporary folder of one test, removed when the test ends.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "crab-tauri-newproject-{test}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn when() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 28)
            .and_then(|d| d.and_hms_opt(14, 30, 0))
            .expect("valid date")
    }

    fn examples_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
    }

    fn library() -> Library {
        AppState::new().library_data().clone()
    }

    fn args(folder: &Path) -> CreateArgs {
        CreateArgs {
            folder: Some(folder.display().to_string()),
            ..CreateArgs::default()
        }
    }

    fn created_path(outcome: &CreateOutcome) -> String {
        match outcome {
            CreateOutcome::Created(status) => status.path.clone().expect("path of the project"),
            CreateOutcome::Exists { .. } => panic!("expected a created project"),
        }
    }

    fn load(path: &str) -> Project {
        Project::load(path).expect("project loads")
    }

    #[test]
    fn default_name_takes_date_then_time_then_number() {
        let dir = TempDir::new("default-name");
        assert_eq!(default_name(dir.path(), when()), "Проект 28.11");
        fs::write(dir.path().join("Проект 28.11.crab"), b"").unwrap();
        assert_eq!(default_name(dir.path(), when()), "Проект 28.11 14-30");
        fs::write(dir.path().join("Проект 28.11 14-30.crab"), b"").unwrap();
        assert_eq!(default_name(dir.path(), when()), "Проект 28.11 14-30 2");
    }

    #[test]
    fn empty_create_makes_esp32_project_without_errors() {
        let dir = TempDir::new("empty");
        let lib = library();
        let mut state = AppState::new();
        let outcome = create_at(&mut state, &lib, args(dir.path()), &examples_path(), when())
            .expect("create");
        let path = created_path(&outcome);
        assert!(path.ends_with("Проект 28.11.crab"), "{path}");
        let project = load(&path);
        assert_eq!(project.config.project.name, "Проект 28.11");
        assert_eq!(project.config.board.fqbn, DEFAULT_FQBN);
        assert_eq!(project.config.board.model, None);
        assert!(project.config.board.host.is_none());
        let errors = state.run("check", &json!({})).expect("check");
        assert_eq!(errors["errors"], json!([]));
        let json = outcome.to_json();
        assert_eq!(json["exists"], json!(false));
        assert_eq!(json["name"], json!("Проект 28.11"));
    }

    #[test]
    fn super_mini_sets_model_and_c3_sets_fqbn_only() {
        let dir = TempDir::new("boards");
        let lib = library();
        let mut state = AppState::new();
        let mini = CreateArgs {
            name: Some("Мини".into()),
            board: Some("esp32c3_supermini".into()),
            ..args(dir.path())
        };
        let outcome = create_at(&mut state, &lib, mini, &examples_path(), when()).unwrap();
        let config = load(&created_path(&outcome)).config.board;
        assert_eq!(config.fqbn, "esp32:esp32:esp32c3");
        assert_eq!(config.model.as_deref(), Some("esp32c3_supermini"));

        let c3 = CreateArgs {
            name: Some("Чип".into()),
            fqbn: Some("esp32:esp32:esp32c3".into()),
            ..args(dir.path())
        };
        let outcome = create_at(&mut state, &lib, c3, &examples_path(), when()).unwrap();
        let config = load(&created_path(&outcome)).config.board;
        assert_eq!(config.fqbn, "esp32:esp32:esp32c3");
        assert_eq!(config.model, None);

        let unknown = CreateArgs {
            name: Some("Нет".into()),
            board: Some("no_such_board".into()),
            ..args(dir.path())
        };
        let err = create_at(&mut state, &lib, unknown, &examples_path(), when()).unwrap_err();
        assert!(err.contains("no_such_board"), "{err}");
    }

    #[test]
    fn example_is_copied_under_new_name_and_example_stays() {
        let dir = TempDir::new("example");
        let source = examples_path().join("pump");
        let before = snapshot(&source);
        let lib = library();
        let mut state = AppState::new();
        let copy = CreateArgs {
            name: Some("Насос тест".into()),
            example: Some("pump".into()),
            description: Some("  Копия  ".into()),
            ..args(dir.path())
        };
        let outcome = create_at(&mut state, &lib, copy, &examples_path(), when()).unwrap();
        let project = load(&created_path(&outcome));
        assert_eq!(project.config.project.name, "Насос тест");
        assert_eq!(project.config.project.description, "Копия");
        assert!(!project.logic.blocks.is_empty());
        assert_eq!(snapshot(&source), before, "example folder changed");
    }

    #[test]
    fn opens_example_copy_directly_with_its_own_board_and_a_unique_path() {
        let dir = TempDir::new("direct-example");
        let lib = library();
        let mut state = AppState::new();
        let samples = examples_path();
        let source = samples.join("zigbee_c6");
        let before = snapshot(&source);
        let first =
            open_example_copy_at(&mut state, &lib, "zigbee_c6", &samples, dir.path()).unwrap();
        let second =
            open_example_copy_at(&mut state, &lib, "zigbee_c6", &samples, dir.path()).unwrap();
        let first = PathBuf::from(first.path.expect("first copy"));
        let second = PathBuf::from(second.path.expect("second copy"));
        assert_ne!(first, second);
        assert!(first.exists() && second.exists());
        let project = Project::load(&second).expect("open second copy");
        assert_eq!(project.config.board.fqbn, "esp32:esp32:esp32c6");
        assert_eq!(project.config.board.port, None);
        assert_eq!(project.config.board.host, None);
        assert!(project.layout.blocks.contains_key("network"));
        assert_eq!(snapshot(&source), before);
    }

    #[test]
    fn zigbee_sensor_example_opens_with_four_placed_c6_channels() {
        let dir = TempDir::new("zigbee-sensor-example");
        let lib = library();
        let samples = examples_path();
        let mut state = AppState::new();
        let opened = open_example_copy_at(
            &mut state,
            &lib,
            "zigbee_c6_sensor_probe",
            &samples,
            dir.path(),
        )
        .unwrap();
        let copy = PathBuf::from(opened.path.expect("safe test copy"));
        let project = Project::load(copy).expect("read the example copy");
        assert_eq!(project.config.board.fqbn, "esp32:esp32:esp32c6");
        assert!(project.config.board.port.is_none());
        let tree = state.tree().unwrap().network.zigbee.unwrap();
        assert!(tree.enabled);
        assert_eq!(tree.sensors.len(), 4);
        assert!(tree.sensors.iter().all(|r| r.placed));
        for i in 0..4 {
            let src = &project.layout.blocks[&format!("source{i}")];
            let sensor = &project.layout.blocks[&format!("sensor{i}")];
            assert!(src.x < sensor.x && src.y == sensor.y);
        }
    }

    #[test]
    fn sparkplug_example_opens_with_mqtt_and_three_visible_rows() {
        let dir = TempDir::new("sparkplug-example");
        let lib = library();
        let mut state = AppState::new();
        let opened =
            open_example_copy_at(&mut state, &lib, "sparkplug", &examples_path(), dir.path())
                .unwrap();
        assert!(PathBuf::from(opened.path.expect("safe test copy")).is_file());
        let network = state.tree().unwrap().network;
        assert!(network
            .services
            .iter()
            .any(|row| row.kind == "mqtt" && row.on));
        let ids: Vec<_> = network
            .sparkplug
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        for expected in ["node", "m_temp", "m_hot"] {
            assert!(ids.contains(&expected), "{ids:?}");
        }
        assert_eq!(ids.len(), 3);
        assert_eq!(network.sparkplug[0].kind, "sparkplug_node");
        assert!(network
            .sparkplug
            .iter()
            .filter(|row| row.kind == "sparkplug_metric")
            .all(|row| row.placed));
    }

    #[test]
    fn example_list_names_pump() {
        let items = examples_list(&examples_path());
        let pump = items.iter().find(|e| e.id == "pump").expect("pump listed");
        assert_eq!(pump.name, "Насос по давлению");
        assert_eq!(pump.category, "Управление и датчики");
        let zigbee = items
            .iter()
            .find(|e| e.id == "zigbee_c6")
            .expect("Zigbee listed");
        let probe = items
            .iter()
            .find(|e| e.id == "zigbee_c6_sensor_probe")
            .expect("Experimental Zigbee sensor example listed");
        assert_eq!(probe.category, zigbee.category);
        assert_eq!(zigbee.category, "Радио");
        for excluded in [
            "selftest_logic",
            "selftest_logic2",
            "selftest_logic3",
            "wasm_block",
        ] {
            assert!(!items.iter().any(|e| e.id == excluded));
        }
    }

    #[test]
    fn existing_name_asks_then_suggests_or_opens() {
        let dir = TempDir::new("exists");
        let lib = library();
        let mut state = AppState::new();
        let first = CreateArgs {
            name: Some("Насос".into()),
            ..args(dir.path())
        };
        create_at(&mut state, &lib, first.clone(), &examples_path(), when()).unwrap();

        let asked = create_at(&mut state, &lib, first.clone(), &examples_path(), when()).unwrap();
        let CreateOutcome::Exists { path, suggested } = &asked else {
            panic!("expected the question");
        };
        assert!(path.ends_with("Насос.crab"));
        assert_eq!(suggested, "Насос 28.11");
        assert_eq!(asked.to_json()["exists"], json!(true));
        assert_eq!(asked.to_json()["suggested"], json!("Насос 28.11"));

        let suggested_args = CreateArgs {
            on_exists: Some(OnExists::Suggested),
            ..first.clone()
        };
        let made = create_at(&mut state, &lib, suggested_args, &examples_path(), when()).unwrap();
        assert!(created_path(&made).ends_with("Насос 28.11.crab"));

        let open_args = CreateArgs {
            on_exists: Some(OnExists::Open),
            ..first
        };
        let opened = create_at(&mut state, &lib, open_args, &examples_path(), when()).unwrap();
        assert!(created_path(&opened).ends_with("Насос.crab"));
    }

    #[test]
    fn network_needs_password_and_keeps_both() {
        let dir = TempDir::new("network");
        let lib = library();
        let mut state = AppState::new();
        let no_password = CreateArgs {
            name: Some("Сеть".into()),
            host: Some("192.168.1.5".into()),
            ..args(dir.path())
        };
        let err = create_at(&mut state, &lib, no_password, &examples_path(), when()).unwrap_err();
        assert_eq!(err, "Для заливки по сети нужен пароль");
        assert!(!dir.path().join("Сеть.crab").exists());

        let with_password = CreateArgs {
            name: Some("Сеть".into()),
            host: Some("192.168.1.5".into()),
            password: Some("секрет".into()),
            ..args(dir.path())
        };
        let outcome = create_at(&mut state, &lib, with_password, &examples_path(), when()).unwrap();
        let project = load(&created_path(&outcome));
        assert_eq!(project.config.board.host.as_deref(), Some("192.168.1.5"));
        assert_eq!(project.config.project.password, "секрет");
    }

    #[test]
    fn forbidden_characters_become_underscores() {
        let dir = TempDir::new("forbidden");
        let lib = library();
        let mut state = AppState::new();
        let named = CreateArgs {
            name: Some("a<b>:c/d".into()),
            ..args(dir.path())
        };
        let outcome = create_at(&mut state, &lib, named, &examples_path(), when()).unwrap();
        assert!(created_path(&outcome).ends_with("a_b__c_d.crab"));
        assert_eq!(file_stem("a|b?c*d\"e\\f"), "a_b_c_d_e_f");
    }

    /// Name and bytes of every file under `dir`, for checking that nothing changed.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for entry in fs::read_dir(&d).expect("read example").flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    let bytes = fs::read(&p).expect("read file");
                    files.push((p, bytes));
                }
            }
        }
        files.sort();
        files
    }
}
