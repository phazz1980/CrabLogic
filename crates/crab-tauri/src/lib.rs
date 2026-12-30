//! Tauri shell of CrabLogic: commands for the front end over the shared project model and the
//! AI command set. The front end is in `ui/`.

mod association;
mod debug;
mod diag;
mod jobs;
mod monitor;
mod netfind;
mod preview;
mod recent;
mod scheme;
mod startup;
mod stats;
mod update;
mod watch;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crab_app::{boards, buses, libview, network, newproject, settings, state, view};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::jobs::{Jobs, Kind, PortItem};
use crab_app::newproject::{CreateArgs, NewProjectOptions};
use crab_app::panel::{HitJson, PaletteGroupJson, PanelGroup, PanelSheet, PanelSheets};
use crab_app::sim::{Action as SimAction, SimFrame, SimHandle, SIM_EVENT};
use crab_app::state::{AppState, EditLock, PanelEdit, PanelSheetEdit, SheetEdit, Status, Tree};
use crab_app::view::{BlockInfo, LogicView};

type Shared<'a> = State<'a, Mutex<AppState>>;

/// Locks the state; a poisoned lock means an earlier command panicked, so the user is told to
/// reopen the project.
fn lock(state: &Mutex<AppState>) -> Result<MutexGuard<'_, AppState>, String> {
    state
        .lock()
        .map_err(|_| "Внутренняя ошибка: перезапустите программу".to_owned())
}

/// Opens the web page of the project in the system browser, for viewing only; the address.
#[tauri::command]
fn open_web_preview(app: tauri::AppHandle) -> Result<String, String> {
    let url = preview::url(&app)?;
    preview::open(&url)?;
    Ok(url)
}

/// Opens the web page of the board (`http://<ip>/`) in the system browser. Only an IPv4 address is
/// accepted, so the command cannot be used to open anything else.
#[tauri::command]
fn open_board_page(ip: String) -> Result<(), String> {
    let ip: std::net::Ipv4Addr = ip
        .trim()
        .parse()
        .map_err(|_| "неверный адрес платы".to_owned())?;
    preview::open(&format!("http://{ip}/"))
}

/// Started by `new_window`: `--new`, with `--example=<id>` to start from an example.
#[derive(serde::Serialize)]
struct NewRequest {
    example: Option<String>,
}

#[tauri::command]
fn new_request() -> Option<NewRequest> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if startup::project_arg(args.iter().cloned()).is_some() {
        return None;
    }
    request_of(args.into_iter().filter_map(|arg| arg.into_string().ok()))
}

fn request_of(args: impl Iterator<Item = String>) -> Option<NewRequest> {
    let args: Vec<String> = args.collect();
    args.iter().any(|a| a == "--new").then(|| NewRequest {
        example: args
            .iter()
            .find_map(|a| a.strip_prefix("--example=").map(str::to_owned)),
    })
}

/// A new project or an example opens in a window of its own: another process, so the project open
/// here, its simulation and its board connection stay as they are.
#[tauri::command]
fn new_window(example: Option<String>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .arg("--new")
        .args(example.map(|id| format!("--example={id}")))
        .spawn()
        .map(drop)
        .map_err(|e| format!("не удалось открыть новое окно: {e}"))
}

#[tauri::command]
fn open_project(handle: AppHandle, state: Shared<'_>, path: String) -> Result<Status, String> {
    release_board(&handle)?;
    let mut app = lock(&state)?;
    app.open(&PathBuf::from(path))?;
    remember(&app);
    Ok(app.status())
}

/// Asks for a project with the system dialog; `None` when cancelled. An old-format project is
/// chosen by its `project.toml` and opened by its folder.
#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn pick_project_file() -> Option<String> {
    use crab_core::project::{is_project_file, LEGACY_PROJECT_EXT, PROJECT_EXT};
    let file = rfd::AsyncFileDialog::new()
        .set_title("Открыть проект")
        .add_filter("Проект CrabLogic", &[PROJECT_EXT, LEGACY_PROJECT_EXT])
        .add_filter("Проект старого формата (project.toml)", &["toml"])
        .pick_file()
        .await?;
    let path = file.path().to_path_buf();
    let path = match path.parent() {
        Some(dir) if !is_project_file(&path) => dir.to_path_buf(),
        _ => path,
    };
    Some(path.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn pick_project_file() -> Option<String> {
    None
}

/// Asks where to save a project (the board copy by default, or «Сохранить как»); `None` when
/// cancelled. The name gets the project extension when the chosen one has none.
#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn pick_save_project_file(
    title: Option<String>,
    file_name: Option<String>,
) -> Option<String> {
    use crab_core::project::PROJECT_EXT;
    let file = rfd::AsyncFileDialog::new()
        .set_title(title.as_deref().unwrap_or("Сохранить проект с платы"))
        .add_filter("Проект CrabLogic", &[PROJECT_EXT])
        .set_file_name(file_name.as_deref().unwrap_or("с_платы.crab"))
        .save_file()
        .await?;
    let mut path = file.path().to_path_buf();
    if path.extension().is_none() {
        path.set_extension(PROJECT_EXT);
    }
    Some(path.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn pick_save_project_file(
    _title: Option<String>,
    _file_name: Option<String>,
) -> Option<String> {
    None
}

#[tauri::command]
fn save_project(state: Shared<'_>, force: Option<bool>) -> Result<Status, String> {
    let mut app = lock(&state)?;
    app.save_with(force.unwrap_or(false))?;
    Ok(app.status())
}

#[tauri::command]
fn save_project_as(
    state: Shared<'_>,
    path: String,
    overwrite: Option<bool>,
) -> Result<Status, String> {
    let mut app = lock(&state)?;
    app.save_as(&PathBuf::from(path), overwrite.unwrap_or(false))?;
    remember(&app);
    Ok(app.status())
}

/// SSIDs remembered on this computer for the parameter `param` of the block type `kind` (the
/// choices of the SSID field).
#[tauri::command]
fn saved_keys(kind: String, param: String) -> Result<Vec<String>, String> {
    let store = crab_core::LocalValues::open_default().map_err(|e| e.to_string())?;
    Ok(store.keys(&kind, &param).map(str::to_owned).collect())
}

/// The value remembered for `key` (e.g. the password of an SSID); `None` when there is none.
#[tauri::command]
fn saved_value(kind: String, param: String, key: String) -> Result<Option<String>, String> {
    let store = crab_core::LocalValues::open_default().map_err(|e| e.to_string())?;
    Ok(store
        .get(&kind, &param, &key)
        .filter(|v| !v.is_empty())
        .map(str::to_owned))
}

#[tauri::command]
fn undo(state: Shared<'_>) -> Result<Status, String> {
    let mut app = lock(&state)?;
    app.check_editable()?;
    app.undo();
    Ok(app.status())
}

#[tauri::command]
fn redo(state: Shared<'_>) -> Result<Status, String> {
    let mut app = lock(&state)?;
    app.check_editable()?;
    app.redo();
    Ok(app.status())
}

#[tauri::command]
fn status(state: Shared<'_>) -> Result<Status, String> {
    Ok(lock(&state)?.status())
}

#[tauri::command]
fn project_tree(state: Shared<'_>) -> Result<Tree, String> {
    lock(&state)?.tree()
}

#[tauri::command(async)]
fn run_command(state: Shared<'_>, name: String, args: Value) -> Result<Value, String> {
    lock(&state)?.run(&name, &args)
}

/// One command of `run_commands`.
#[derive(serde::Deserialize)]
struct CommandCall {
    name: String,
    #[serde(default)]
    args: Value,
}

/// Runs commands in order as one undo step; any error puts the project back as it was.
#[tauri::command(async)]
fn run_commands(state: Shared<'_>, cmds: Vec<CommandCall>) -> Result<Vec<Value>, String> {
    let cmds: Vec<(String, Value)> = cmds.into_iter().map(|c| (c.name, c.args)).collect();
    lock(&state)?.run_batch(&cmds)
}

/// Changes an array or a structure (specs/tauri-ui/left-panel.md, stage 2).
#[tauri::command]
fn data_edit(state: Shared<'_>, edit: state::DataEdit) -> Result<Option<String>, String> {
    lock(&state)?.data_edit(&edit)
}

/// Turns a network service on or off, or adds an MQTT topic (left panel, «Сеть»).
#[tauri::command]
fn service_edit(state: Shared<'_>, edit: network::ServiceEdit) -> Result<(), String> {
    lock(&state)?.service_edit(&edit)
}

/// Changes UARTs, Modbus and radio blocks (left panel, stages 4 and 5).
#[tauri::command]
fn bus_edit(state: Shared<'_>, edit: buses::BusEdit) -> Result<(), String> {
    lock(&state)?.bus_edit(&edit)
}

/// Saves a block of «Блоки проекта» into the user library.
#[tauri::command]
fn project_block_save(state: Shared<'_>, kind: String) -> Result<(), String> {
    lock(&state)?.save_project_block(&kind)
}

#[tauri::command]
fn logic_view(state: Shared<'_>) -> Result<LogicView, String> {
    lock(&state)?.logic_view()
}

/// The widgets that a «Виджет веб» / «Виджет экран» card can show: those not on a sheet yet.
#[tauri::command]
fn widget_choices(state: Shared<'_>, screen: bool) -> Result<Vec<view::WidgetChoice>, String> {
    lock(&state)?.widget_choices(screen)
}

#[tauri::command]
fn block_info(state: Shared<'_>, id: String) -> Result<BlockInfo, String> {
    lock(&state)?.block_info(&id)
}

#[tauri::command]
fn logic_copy(state: Shared<'_>, ids: Vec<String>) -> Result<String, String> {
    lock(&state)?.logic_copy(&ids)
}

#[tauri::command]
fn logic_paste(
    state: Shared<'_>,
    text: String,
    sheet: u32,
    x: f32,
    y: f32,
) -> Result<Vec<String>, String> {
    lock(&state)?.logic_paste(&text, sheet, x, y)
}

/// The sheets of the electrical panel: the list with the title sheet first, see `panel.rs`.
#[tauri::command]
fn panel_sheets(state: Shared<'_>) -> Result<PanelSheets, String> {
    lock(&state)?.panel_sheets()
}

/// One sheet of the electrical panel with its drawing; `index` counts from 0.
#[tauri::command]
fn panel_sheet(state: Shared<'_>, index: usize) -> Result<PanelSheet, String> {
    lock(&state)?.panel_sheet(index)
}

/// What a mouse press on the sheet `index` grabs at (`x`, `y`) in units of the page, within `tol`
/// (see `specs/tauri-ui/panel-api.md`). `null` on empty paper.
#[tauri::command]
fn panel_hit(
    state: Shared<'_>,
    index: usize,
    x: f32,
    y: f32,
    tol: f32,
    shift: bool,
) -> Result<Option<HitJson>, String> {
    lock(&state)?.panel_hit(index, x, y, tol, shift)
}

/// The devices and wires the rubber-band frame from `(x0, y0)` to `(x1, y1)` takes on the sheet `index`.
#[tauri::command]
fn panel_group(
    state: Shared<'_>,
    index: usize,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> Result<PanelGroup, String> {
    lock(&state)?.panel_group(index, x0, y0, x1, y1)
}

/// The palette of the panel: the groups with their entries and pictures.
#[tauri::command]
fn panel_palette(state: Shared<'_>) -> Result<Vec<PaletteGroupJson>, String> {
    lock(&state)?.panel_palette()
}

/// Drops the palette entry `palette_id` on the sheet `index` at `(x, y)`; returns the new device.
#[tauri::command]
fn panel_drop(
    state: Shared<'_>,
    palette_id: String,
    index: usize,
    x: f32,
    y: f32,
) -> Result<Value, String> {
    let id = lock(&state)?.panel_drop(&palette_id, index, x, y)?;
    Ok(json!({ "id": id }))
}

/// Pastes copies of the devices `devices` on the sheet `index`, moved by `(dx, dy)`; returns the
/// new designations.
#[tauri::command]
fn panel_paste(
    state: Shared<'_>,
    devices: Vec<String>,
    index: usize,
    dx: f32,
    dy: f32,
) -> Result<Vec<String>, String> {
    lock(&state)?.panel_paste(&devices, index, dx, dy)
}

/// A change of the manual layout: `{edit: {kind: "move" | "bend" | "jog" | "reset", key, …}}`.
#[tauri::command]
fn panel_layout_edit(state: Shared<'_>, edit: PanelEdit) -> Result<(), String> {
    lock(&state)?.panel_layout_edit(edit)
}

#[tauri::command]
fn panel_sheet_edit(state: Shared<'_>, edit: PanelSheetEdit) -> Result<(), String> {
    lock(&state)?.panel_sheet_edit(edit)
}

/// Deletes the wire `key` of the panel (a hand-drawn one is removed, an automatic one is cut).
#[tauri::command]
fn panel_delete_wire(state: Shared<'_>, key: String) -> Result<(), String> {
    lock(&state)?.panel_delete_wire(&key)
}

/// Connects the terminal `from` (`K1:A1`) to what a wire released at `(x, y)` on the sheet `index`
/// ends on (see `AppState::panel_connect`).
#[tauri::command]
fn panel_connect(
    state: Shared<'_>,
    index: usize,
    from: String,
    x: f32,
    y: f32,
    tol: f32,
) -> Result<(), String> {
    lock(&state)?.panel_connect(index, &from, x, y, tol)
}

/// Checks the project: the `check` command of the shared set (errors, warnings, order).
#[tauri::command(async)]
fn check_project(state: Shared<'_>) -> Result<Value, String> {
    let mut s = lock(&state)?;
    if let Ok(p) = s.project_copy() {
        stats::check_errors(&p, s.library_data());
    }
    s.run("check", &json!({}))
}

/// Builds the modules of the sheets: the `build` command of the shared set.
#[tauri::command(async)]
fn build_modules(state: Shared<'_>) -> Result<Value, String> {
    lock(&state)?.run("build", &json!({}))
}

/// Choices of the «Новый проект» window: folder, default name, controllers, boards, examples.
#[tauri::command]
fn new_project_options(state: Shared<'_>) -> Result<NewProjectOptions, String> {
    let app = lock(&state)?;
    Ok(newproject::options(app.library_data(), newproject::now()))
}

#[tauri::command]
fn open_example_copy(handle: AppHandle, state: Shared<'_>, id: String) -> Result<Status, String> {
    release_board(&handle)?;
    let mut app = lock(&state)?;
    let lib = app.library_data().clone();
    let status = newproject::open_example_copy(&mut app, &lib, &id)?;
    remember(&app);
    Ok(status)
}

/// Creates a project and opens it. The answer is the state of the open project, or
/// `{"exists": true, "path", "suggested"}` when the file exists and no answer was given.
#[tauri::command]
fn create_project(handle: AppHandle, state: Shared<'_>, args: CreateArgs) -> Result<Value, String> {
    release_board(&handle)?;
    let mut app = lock(&state)?;
    // The library is copied: the project is written while the state is borrowed mutably.
    let lib = app.library_data().clone();
    let created = newproject::create(&mut app, &lib, args)?.to_json();
    remember(&app);
    Ok(created)
}

#[tauri::command(async)]
fn list_ports() -> Result<Vec<PortItem>, String> {
    jobs::list_ports()
}

/// Offer initial USB preparation only in a distribution with pinned managed assets.
#[tauri::command]
fn ota_preparation_available(host: Option<String>) -> Result<bool, String> {
    #[cfg(not(windows))]
    return Ok(false);
    #[cfg(windows)]
    {
        let Some(dir) = crab_build::flash::firmware_dir() else { return Ok(false); };
        if !dir.join("esp32c6-ota").join("main.bin").is_file() { return Ok(false); }
        if let Some(host) = host {
            if crab_update_host::desktop_ota::resolve_network_profile(
                crab_core::local::config_dir().as_deref(), &crab_debug::net::with_port(&host), None,
            )?.is_some() { return Ok(false); }
        }
        Ok(true)
    }
}

/// Uploads the modules in the background; `port` null means the project's port or address, else
/// the only USB port. Progress comes as `job` events.
#[tauri::command(async)]
fn upload(
    app: AppHandle,
    state: Shared<'_>,
    running: State<'_, Jobs>,
    mon: State<'_, monitor::MonitorSlot>,
    port: Option<String>,
    debug: bool,
    force_master: Option<bool>,
    prepare_ota: Option<bool>,
) -> Result<Value, String> {
    let guard = running.begin()?;
    mon.release(&app);
    debug::stop_session(&app);
    let (project, lib, library_dir) = {
        let mut s = lock(&state)?;
        // The upload takes the project file from disk: unsaved edits go there first.
        if s.status().dirty {
            s.save()?;
        }
        // With debugging the session connects after the upload, so it needs the library too.
        (
            s.project_copy()?,
            debug.then(|| s.library_data().clone()),
            std::path::absolute(s.builtin_library_dir()).map_err(|e| e.to_string())?,
        )
    };
    let link = port.clone();
    let debug_app = app.clone();
    jobs::spawn(app, Kind::Upload, guard, move |progress| {
        let text =
            crab_ai::upload_project_progress(&project, port, debug, force_master.unwrap_or(false), prepare_ota.unwrap_or(false), Some(&library_dir), progress)?;
        stats::board(&project);
        stats::features(&project, debug, false, false);
        let Some(lib) = lib else {
            return Ok(text);
        };
        // The modules run the debug firmware: connect to them; a failure is reported in the text.
        match debug::connect(&debug_app, project, lib, link) {
            Ok(frame) if frame.online => Ok(format!("{text}. Отладка подключена")),
            Ok(frame) => Ok(format!("{text}. Отладка не подключилась: {}", frame.status)),
            Err(e) => Ok(format!("{text}. Отладка не подключилась: {e}")),
        }
    });
    Ok(json!({}))
}

/// Reads the project copy stored on the board and saves it as `output` (the save dialog already
/// asked about replacing). `link` is a port, a network address or null for the only USB port.
/// Errors are the text of the command line.
#[tauri::command]
async fn pull_project(
    app: AppHandle,
    running: State<'_, Jobs>,
    mon: State<'_, monitor::MonitorSlot>,
    link: Option<String>,
    password: Option<String>,
    output: String,
) -> Result<String, String> {
    let _guard = running.begin()?;
    mon.release(&app);
    debug::stop_session(&app);
    let password = password.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        crab_ai::pull_project(Path::new(&output), link, &password).map(|_| output)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Flashes the Rust master in the background; progress comes as `job` events.
#[tauri::command]
fn flash_master(
    app: AppHandle,
    state: Shared<'_>,
    running: State<'_, Jobs>,
    mon: State<'_, monitor::MonitorSlot>,
    port: Option<String>,
) -> Result<Value, String> {
    let guard = running.begin()?;
    mon.release(&app);
    debug::stop_session(&app);
    let project = lock(&state)?.project_copy()?;
    jobs::spawn(app, Kind::Flash, guard, move |progress| {
        let text = jobs::flash_master(&project, port.as_deref(), progress)?;
        stats::board(&project);
        Ok(text)
    });
    Ok(json!({}))
}

/// Makes the board on USB match the project's network settings: the key of the password, or an
/// open or closed network when there is none. `port` null means the only USB port.
#[tauri::command]
async fn write_net_key(
    app: AppHandle,
    state: Shared<'_>,
    running: State<'_, Jobs>,
    mon: State<'_, monitor::MonitorSlot>,
    port: Option<String>,
) -> Result<String, String> {
    let guard = running.begin()?;
    mon.release(&app);
    debug::stop_session(&app);
    let project = lock(&state)?.project_copy()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let port = match port {
            Some(port) if crab_build::net_link::looks_like_address(&port) => {
                return Err("Ключ записывается по USB — выберите COM-порт".to_owned());
            }
            Some(port) => port,
            None => crab_build::flash::single_usb_port().map_err(|e| e.to_string())?,
        };
        let state = jobs::set_net_state(&port, &project)?;
        Ok(format!("Плата на {port}: {}", jobs::net_state_text(state)))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A change of the logic sheets: name and flags, swap, delete with the blocks.
#[tauri::command]
fn sheet_edit(state: Shared<'_>, edit: SheetEdit) -> Result<Status, String> {
    let mut app = lock(&state)?;
    app.sheet_edit(&edit)?;
    Ok(app.status())
}

/// The block library of the right panel, as in the egui editor.
#[tauri::command]
fn library_view(state: Shared<'_>) -> Result<libview::LibraryView, String> {
    Ok(lock(&state)?.library_view())
}

/// A change of `user_library/` (folders, blocks); the library is read again after it.
#[derive(Debug, serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum UserLibEdit {
    CreateFolder { parent: String, name: String },
    RenameFolder { path: String, name: String },
    DeleteFolder { path: String },
    DeleteBlock { kind: String },
    MoveBlock { kind: String, folder: String },
}

#[tauri::command]
fn user_library_edit(state: Shared<'_>, edit: UserLibEdit) -> Result<libview::LibraryView, String> {
    let mut app = lock(&state)?;
    let dir = app.user_library_dir();
    let lib = app.library_data();
    let result = match &edit {
        UserLibEdit::CreateFolder { parent, name } => libview::create_folder(&dir, parent, name),
        UserLibEdit::RenameFolder { path, name } => libview::rename_folder(&dir, path, name),
        UserLibEdit::DeleteFolder { path } => libview::delete_folder(&dir, path),
        UserLibEdit::DeleteBlock { kind } => libview::delete_block(lib, &dir, kind),
        UserLibEdit::MoveBlock { kind, folder } => libview::move_block(lib, &dir, kind, folder),
    };
    // Read again even after an error: a part of the change may be on disk.
    app.reload_library();
    result.map(|()| app.library_view())
}

/// The running simulation, if any (contract `specs/tauri-ui/sim-api.md`). Its commands are async:
/// a synchronous Tauri command runs on the window thread, and waiting there for the simulation
/// thread made the window stutter.
#[derive(Default)]
struct SimSlot(Mutex<Option<SimHandle>>);

fn sim_lock(slot: &SimSlot) -> Result<MutexGuard<'_, Option<SimHandle>>, String> {
    slot.0
        .lock()
        .map_err(|_| "Внутренняя ошибка: перезапустите программу".to_owned())
}

/// Stops the simulation, if any: its handle is dropped, which stops the thread. The schema is
/// editable again.
pub(crate) fn stop_sim(app: &AppHandle) -> Result<(), String> {
    app.state::<Arc<EditLock>>().set_sim(false);
    sim_lock(&app.state::<SimSlot>())?.take();
    Ok(())
}

/// Stops the debug session and the simulation: the project is about to be replaced.
fn release_board(app: &AppHandle) -> Result<(), String> {
    debug::stop_session(app);
    stop_sim(app)
}

/// Runs `f` on the simulation; an error when it is not started.
fn with_sim<T>(
    slot: &SimSlot,
    f: impl FnOnce(&SimHandle) -> Result<T, String>,
) -> Result<T, String> {
    match sim_lock(slot)?.as_ref() {
        Some(sim) => f(sim),
        None => Err("симуляция не запущена".to_owned()),
    }
}

/// Starts (or restarts) the simulation of the open project; values come as `sim` events.
#[tauri::command]
async fn sim_start(
    app: AppHandle,
    state: Shared<'_>,
    slot: State<'_, SimSlot>,
) -> Result<SimFrame, String> {
    let (project, lib) = {
        let s = lock(&state)?;
        (s.project_copy()?, s.library_data().clone())
    };
    debug::stop_session(&app);
    // The old thread stops when its handle is dropped.
    stop_sim(&app)?;
    // Locked before the build starts: the simulation runs on this copy of the project.
    let edit_lock = app.state::<Arc<EditLock>>().inner().clone();
    edit_lock.set_sim(true);
    let emit_app = app.clone();
    let started = SimHandle::start(project, lib, move |frame| {
        let _ = emit_app.emit(SIM_EVENT, frame);
    });
    let (handle, frame) = match started {
        Ok(started) => started,
        Err(e) => {
            edit_lock.set_sim(false);
            return Err(e);
        }
    };
    *sim_lock(&slot)? = Some(handle);
    Ok(frame)
}

#[tauri::command]
async fn sim_stop(app: AppHandle) -> Result<(), String> {
    stop_sim(&app)
}

#[tauri::command]
async fn sim_control(
    slot: State<'_, SimSlot>,
    action: SimAction,
    step_ms: Option<u32>,
) -> Result<(), String> {
    with_sim(&slot, |sim| sim.control(action, step_ms))
}

#[tauri::command]
async fn sim_speed(slot: State<'_, SimSlot>, speed: f64) -> Result<(), String> {
    with_sim(&slot, |sim| sim.speed(speed))
}

#[tauri::command]
async fn sim_set(slot: State<'_, SimSlot>, port: String, value: Value) -> Result<(), String> {
    with_sim(&slot, |sim| sim.set(port, value))
}

/// After an edit: the simulation follows the schema when it changed; nothing when it is off.
#[tauri::command]
async fn sim_sync(state: Shared<'_>, slot: State<'_, SimSlot>) -> Result<(), String> {
    let guard = sim_lock(&slot)?;
    let Some(sim) = guard.as_ref() else {
        return Ok(());
    };
    let project = lock(&state)?.project_copy()?;
    sim.sync(project)
}

/// Remembers the open project, to open it again at the next start.
fn remember(app: &AppState) {
    if let Some(path) = app.status().path {
        recent::save_last_project(Path::new(&path));
    }
}

#[tauri::command]
fn editor_settings() -> settings::EditorSettings {
    settings::load_editor_settings()
}

/// One page of the built-in help: its id and the title from its first heading.
#[derive(serde::Serialize)]
struct HelpPageJson {
    id: String,
    title: String,
}

#[tauri::command]
fn help_pages() -> Vec<HelpPageJson> {
    crab_core::help::PAGES
        .iter()
        .map(|(id, text)| HelpPageJson {
            id: (*id).to_owned(),
            title: crab_core::help::title(id, text).to_owned(),
        })
        .collect()
}

/// Markdown of a help page in the language of the editor (Russian when there is no translation).
#[tauri::command]
fn help_page(id: String) -> Result<String, String> {
    let lang = settings::load_editor_settings().language;
    crab_core::help::page(&lang, &id)
        .map(str::to_owned)
        .ok_or_else(|| format!("нет страницы справки «{id}»"))
}

#[tauri::command]
fn save_editor_settings(
    settings: settings::EditorSettings,
) -> Result<settings::EditorSettings, String> {
    settings::save_editor_settings(&settings)
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn pick_wamrc_file() -> Option<String> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Выбрать wamrc")
        .pick_file()
        .await?;
    Some(file.path().to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn pick_wamrc_file() -> Option<String> {
    None
}

#[tauri::command]
fn project_file_association() -> association::Association {
    association::status()
}

#[cfg(windows)]
#[tauri::command]
fn register_file_assoc() -> Result<(), String> {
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
#[tauri::command]
fn register_file_assoc() -> Result<(), String> {
    Err("Регистрация ассоциаций доступна только на Windows".to_owned())
}

#[tauri::command]
fn is_fullscreen(window: tauri::WebviewWindow) -> Result<bool, String> {
    window.is_fullscreen().map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_fullscreen(window: tauri::WebviewWindow) -> Result<bool, String> {
    let next = !window.is_fullscreen().map_err(|e| e.to_string())?;
    window.set_fullscreen(next).map_err(|e| e.to_string())?;
    Ok(next)
}

#[tauri::command]
fn project_settings(state: Shared<'_>) -> Result<settings::ProjectSettings, String> {
    lock(&state)?.project_settings()
}

#[tauri::command]
fn save_project_settings(
    state: Shared<'_>,
    settings: settings::ProjectSettings,
) -> Result<Status, String> {
    let mut app = lock(&state)?;
    app.save_project_settings(&settings)?;
    Ok(app.status())
}

#[tauri::command]
fn board_list(state: Shared<'_>) -> Result<Vec<boards::BoardSummary>, String> {
    Ok(boards::list(lock(&state)?.library_data()))
}

#[tauri::command]
fn board_get(state: Shared<'_>, id: String) -> Result<boards::BoardRecord, String> {
    boards::get(lock(&state)?.library_data(), &id)
}

#[tauri::command]
fn board_chip_pins(chip: String) -> Result<Vec<boards::ChipPinOption>, String> {
    boards::chip_pins(&chip)
}

#[tauri::command]
fn board_save(
    state: Shared<'_>,
    def: crab_core::BoardDef,
    docs: Option<String>,
) -> Result<String, String> {
    let mut app = lock(&state)?;
    let user_dir = app.user_library_dir();
    let dir = boards::save(&user_dir, &def, docs.as_deref().unwrap_or(""))?;
    app.reload_library();
    Ok(dir)
}

#[tauri::command]
fn board_delete(state: Shared<'_>, id: String) -> Result<(), String> {
    let mut app = lock(&state)?;
    let dir = app.user_library_dir();
    boards::delete(&dir, &id)?;
    app.reload_library();
    Ok(())
}

#[tauri::command(async)]
fn monitor_start(
    app: AppHandle,
    state: Shared<'_>,
    mon: State<'_, monitor::MonitorSlot>,
    running: State<'_, Jobs>,
    port: Option<String>,
    baud: u32,
) -> Result<monitor::MonitorEvent, String> {
    running.ensure_idle()?;
    let project_port = lock(&state)?.project_settings().ok().and_then(|s| s.port);
    // The debug session owns the port: the monitor shows its console and the session goes on.
    if debug::is_active(&app) {
        mon.release(&app);
        debug::attach_console(true);
        return Ok(monitor::MonitorEvent {
            connected: true,
            status: debug::CONSOLE_STATUS.to_owned(),
            lines: Vec::new(),
            note: Some("монитор показывает консоль отладки; отладка не прерывается".to_owned()),
        });
    }
    let target = monitor::resolve_port(port, project_port)?;
    debug::attach_console(false);
    Ok(mon.start(app, target, baud))
}

/// Connects to the board for online debugging (`specs/tauri-debug`): on `link` (`COM5`, `tcp:host`)
/// or on the link of the project. Values come as `debug` events.
#[tauri::command]
async fn debug_connect(
    app: AppHandle,
    state: Shared<'_>,
    running: State<'_, Jobs>,
    link: Option<String>,
) -> Result<debug::DebugFrame, String> {
    running.ensure_idle()?;
    let (project, lib) = {
        let s = lock(&state)?;
        (s.project_copy()?, s.library_data().clone())
    };
    // Building the modules takes time: it runs off the window thread.
    tauri::async_runtime::spawn_blocking(move || debug::connect(&app, project, lib, link))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn debug_disconnect(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || debug::stop_session(&app))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn debug_reset_stats(app: AppHandle) -> Result<(), String> {
    debug::reset_stats(&app)
}

#[tauri::command]
fn debug_journal(app: AppHandle, open: bool) -> Result<Vec<String>, String> {
    debug::diagnostic_journal(&app, open)
}

/// Writes, forces or releases a row of the values window (`set`, `force`, `release`).
#[tauri::command]
fn debug_set_value(
    app: AppHandle,
    index: u32,
    mode: String,
    value: Option<Value>,
) -> Result<(), String> {
    debug::set_value(&app, index, &mode, value.as_ref())
}

/// Read the effective, live settings of a block from the module the board is running.
#[tauri::command]
async fn debug_params(app: AppHandle, block: String) -> Result<debug::params::Params, String> {
    tauri::async_runtime::spawn_blocking(move || debug::params::read(&app, &block))
        .await
        .map_err(|e| e.to_string())?
}

/// Set or clear a temporary scalar override; resolve only after the board confirms it.
#[tauri::command]
async fn debug_set_param(
    app: AppHandle,
    session_id: String,
    block: String,
    param: String,
    value: Value,
) -> Result<debug::params::ParamState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        debug::params::write(
            &app,
            &session_id,
            &block,
            &param,
            (!value.is_null()).then_some(&value),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Forces the output `port` (`"block.port"`) to `value`.
#[tauri::command]
fn debug_set(app: AppHandle, port: String, value: Value) -> Result<(), String> {
    debug::force(&app, &port, Some(&value))
}

/// Releases the output `port`, or every forced value when `port` is null.
#[tauri::command]
fn debug_release(app: AppHandle, port: Option<String>) -> Result<(), String> {
    debug::release(&app, port.as_deref())
}

#[tauri::command]
fn monitor_stop(app: AppHandle, mon: State<'_, monitor::MonitorSlot>) -> Result<(), String> {
    debug::attach_console(false);
    mon.stop(&app);
    Ok(())
}

#[tauri::command]
fn monitor_send(
    app: AppHandle,
    mon: State<'_, monitor::MonitorSlot>,
    data: String,
) -> Result<(), String> {
    if debug::console_attached() {
        return debug::console_input(&app, data.into_bytes());
    }
    mon.send(data.into_bytes())
}

fn window_title(version: &str, build_time: &str) -> String {
    if build_time.is_empty() {
        format!("CrabLogic {version}")
    } else {
        format!("CrabLogic {version} ({build_time})")
    }
}

#[cfg(test)]
mod window_title_tests {
    use super::window_title;

    #[test]
    fn intermediate_build_shows_local_time_after_version() {
        assert_eq!(
            window_title("2.9.2", "2026-12-16 12:18"),
            "CrabLogic 2.9.2 (2026-12-16 12:18)"
        );
    }

    #[test]
    fn release_shows_only_version() {
        assert_eq!(window_title("2.9.2", ""), "CrabLogic 2.9.2");
    }
}

/// Starts the application window with the project that was open at closing.
pub fn run() {
    let mut state = AppState::new();
    let args = std::env::args_os().skip(1);
    if let Some(path) =
        startup::initial_project(args, new_request().is_some(), recent::last_project)
    {
        if let Err(error) = state.open(&path) {
            // An invalid explicit project must never open the last project instead.
            eprintln!("Cannot open {}: {error}", path.display());
        }
    }
    stats::startup();
    update::clean_old_files();
    let edit_lock = state.edit_lock();
    tauri::Builder::default()
        .on_window_event(|window, event| {
            if window.label() == "plots" && matches!(event, tauri::WindowEvent::Destroyed) {
                debug::plots::stop_plots(window.app_handle());
            }
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(plot) = window.get_webview_window("plots") {
                    let _ = plot.destroy();
                }
            }
        })
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                window.set_title(&window_title(
                    env!("CARGO_PKG_VERSION"),
                    env!("CRAB_BUILD_TIME"),
                ))?;
            }
            Ok(())
        })
        .manage(Mutex::new(state))
        .manage(edit_lock)
        .manage(Jobs::default())
        .manage(SimSlot::default())
        .manage(monitor::MonitorSlot::default())
        .manage(debug::DebugSlot::default())
        .register_uri_scheme_protocol(scheme::SCHEME, scheme::handle)
        .invoke_handler(tauri::generate_handler![
            update::check_update,
            update::open_release_page,
            update::install_update,
            netfind::find_boards,
            netfind::find_mqtt_boards,
            netfind::board_ip_usb,
            stats::telemetry_consent,
            stats::telemetry_set_consent,
            stats::telemetry_preview,
            open_web_preview,
            open_board_page,
            open_project,
            pick_project_file,
            pick_save_project_file,
            save_project,
            save_project_as,
            saved_keys,
            saved_value,
            undo,
            redo,
            status,
            project_tree,
            run_command,
            run_commands,
            logic_view,
            logic_copy,
            logic_paste,
            project_block_save,
            data_edit,
            service_edit,
            bus_edit,
            block_info,
            widget_choices,
            check_project,
            panel_sheets,
            panel_sheet,
            panel_hit,
            panel_group,
            panel_palette,
            panel_drop,
            panel_paste,
            panel_layout_edit,
            panel_sheet_edit,
            panel_delete_wire,
            panel_connect,
            build_modules,
            list_ports,
            ota_preparation_available,
            upload,
            pull_project,
            flash_master,
            write_net_key,
            new_project_options,
            new_request,
            new_window,
            create_project,
            open_example_copy,
            sheet_edit,
            library_view,
            user_library_edit,
            sim_start,
            sim_stop,
            sim_control,
            sim_speed,
            sim_set,
            sim_sync,
            editor_settings,
            save_editor_settings,
            help_pages,
            help_page,
            pick_wamrc_file,
            project_file_association,
            register_file_assoc,
            is_fullscreen,
            toggle_fullscreen,
            project_settings,
            save_project_settings,
            board_list,
            board_get,
            board_chip_pins,
            board_save,
            board_delete,
            monitor_start,
            debug_reset_stats,
            debug_journal,
            debug_set_value,
            debug_params,
            debug_set_param,
            debug::plots::open_plot,
            debug::plots::visible_outputs,
            debug::plots::debug_observation,
            debug::plots::plot_frame,
            debug::plots::remove_plot,
            debug::plots::pin_plot,
            monitor_stop,
            monitor_send,
            debug_connect,
            debug_disconnect,
            debug_set,
            debug_release,
        ])
        .run(tauri::generate_context!())
        .expect("ошибка запуска CrabLogic");
}
