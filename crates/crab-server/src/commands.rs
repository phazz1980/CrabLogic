//! Dispatches Tauri-compatible UI commands against a guest session's `AppState`.
//!
//! Hardware, USB/network flashing, board debugging and server-disk mutation commands are
//! intentionally sandboxed in demo mode.

use std::sync::Arc;

use crab_app::boards;
use crab_app::buses::BusEdit;
use crab_app::network::ServiceEdit;
use crab_app::newproject::{self, CreateArgs};
use crab_app::settings::{EditorSettings, ProjectSettings};
use crab_app::sim::{Action as SimAction, SimHandle, SIM_EVENT};
use crab_app::state::{DataEdit, PanelEdit, PanelSheetEdit, SheetEdit};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::sessions::{Session, SessionStore, SimLease};

const DEMO_DESKTOP_ONLY: &str =
    "В браузерном демо недоступно — скачайте настольную версию CrabLogic";

fn parse<T: for<'de> Deserialize<'de>>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| format!("неверные параметры команды: {e}"))
}

fn ok<T: serde::Serialize>(val: T) -> Result<Value, String> {
    serde_json::to_value(val).map_err(|e| e.to_string())
}

/// Runs one named command for `session`. Blocking commands (`build_modules`, `check_project`,
/// `sim_start`, `create_project`) execute on the blocking thread pool.
pub async fn execute(
    store: Arc<SessionStore>,
    session: Arc<Session>,
    cmd: &str,
    args: Value,
) -> Result<Value, String> {
    match cmd {
        // ---- project status & navigation ----
        "status" => ok(session.lock_state()?.status()),
        "project_tree" => ok(session.lock_state()?.tree()?),
        "logic_view" => ok(session.lock_state()?.logic_view()?),
        "library_view" => ok(session.lock_state()?.library_view()),
        "open_web_preview" => ok("/view.html?source=crab&adapter=sim"),

        // ---- editing ----
        "undo" => {
            let mut app = session.lock_state()?;
            app.check_editable()?;
            app.undo();
            ok(app.status())
        }
        "redo" => {
            let mut app = session.lock_state()?;
            app.check_editable()?;
            app.redo();
            ok(app.status())
        }
        "run_command" => {
            #[derive(Deserialize)]
            struct Args {
                name: String,
                #[serde(default)]
                args: Value,
            }
            let p: Args = parse(args)?;
            let mut app = session.lock_state()?;
            app.run(&p.name, &p.args)
        }
        "block_info" => {
            #[derive(Deserialize)]
            struct Args {
                id: String,
            }
            let p: Args = parse(args)?;
            ok(session.lock_state()?.block_info(&p.id)?)
        }
        "widget_choices" => {
            #[derive(Deserialize)]
            struct Args {
                screen: bool,
            }
            let p: Args = parse(args)?;
            ok(session.lock_state()?.widget_choices(p.screen)?)
        }
        "logic_copy" => {
            #[derive(Deserialize)]
            struct Args {
                ids: Vec<String>,
            }
            let p: Args = parse(args)?;
            ok(session.lock_state()?.logic_copy(&p.ids)?)
        }
        "logic_paste" => {
            #[derive(Deserialize)]
            struct Args {
                text: String,
                sheet: u32,
                x: f32,
                y: f32,
            }
            let p: Args = parse(args)?;
            ok(session
                .lock_state()?
                .logic_paste(&p.text, p.sheet, p.x, p.y)?)
        }
        "data_edit" => {
            #[derive(Deserialize)]
            struct Args {
                edit: DataEdit,
            }
            let p: Args = parse(args)?;
            ok(session.lock_state()?.data_edit(&p.edit)?)
        }
        "service_edit" => {
            #[derive(Deserialize)]
            struct Args {
                edit: ServiceEdit,
            }
            let p: Args = parse(args)?;
            session.lock_state()?.service_edit(&p.edit)?;
            Ok(Value::Null)
        }
        "bus_edit" => {
            #[derive(Deserialize)]
            struct Args {
                edit: BusEdit,
            }
            let p: Args = parse(args)?;
            session.lock_state()?.bus_edit(&p.edit)?;
            Ok(Value::Null)
        }
        "sheet_edit" => {
            #[derive(Deserialize)]
            struct Args {
                edit: SheetEdit,
            }
            let p: Args = parse(args)?;
            let mut app = session.lock_state()?;
            app.sheet_edit(&p.edit)?;
            ok(app.status())
        }

        // ---- electrical panel ----
        "panel_sheets" => ok(session.lock_state()?.panel_sheets()?),
        "panel_sheet" => {
            #[derive(Deserialize)]
            struct Args {
                index: usize,
            }
            let p: Args = parse(args)?;
            ok(session.lock_state()?.panel_sheet(p.index)?)
        }
        "panel_hit" => {
            #[derive(Deserialize)]
            struct Args {
                index: usize,
                x: f32,
                y: f32,
                tol: f32,
                #[serde(default)]
                shift: bool,
            }
            let p: Args = parse(args)?;
            ok(session
                .lock_state()?
                .panel_hit(p.index, p.x, p.y, p.tol, p.shift)?)
        }
        "panel_group" => {
            #[derive(Deserialize)]
            struct Args {
                index: usize,
                x0: f32,
                y0: f32,
                x1: f32,
                y1: f32,
            }
            let p: Args = parse(args)?;
            ok(session
                .lock_state()?
                .panel_group(p.index, p.x0, p.y0, p.x1, p.y1)?)
        }
        "panel_palette" => ok(session.lock_state()?.panel_palette()?),
        "panel_drop" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(rename = "paletteId", alias = "palette_id")]
                palette_id: String,
                index: usize,
                x: f32,
                y: f32,
            }
            let p: Args = parse(args)?;
            let id = session
                .lock_state()?
                .panel_drop(&p.palette_id, p.index, p.x, p.y)?;
            Ok(json!({ "id": id }))
        }
        "panel_paste" => {
            #[derive(Deserialize)]
            struct Args {
                devices: Vec<String>,
                index: usize,
                dx: f32,
                dy: f32,
            }
            let p: Args = parse(args)?;
            ok(session
                .lock_state()?
                .panel_paste(&p.devices, p.index, p.dx, p.dy)?)
        }
        "panel_layout_edit" => {
            #[derive(Deserialize)]
            struct Args {
                edit: PanelEdit,
            }
            let p: Args = parse(args)?;
            session.lock_state()?.panel_layout_edit(p.edit)?;
            Ok(Value::Null)
        }
        "panel_sheet_edit" => {
            #[derive(Deserialize)]
            struct Args {
                edit: PanelSheetEdit,
            }
            let p: Args = parse(args)?;
            session.lock_state()?.panel_sheet_edit(p.edit)?;
            Ok(Value::Null)
        }
        "panel_delete_wire" => {
            #[derive(Deserialize)]
            struct Args {
                key: String,
            }
            let p: Args = parse(args)?;
            session.lock_state()?.panel_delete_wire(&p.key)?;
            Ok(Value::Null)
        }
        "panel_connect" => {
            #[derive(Deserialize)]
            struct Args {
                index: usize,
                from: String,
                x: f32,
                y: f32,
                tol: f32,
            }
            let p: Args = parse(args)?;
            session
                .lock_state()?
                .panel_connect(p.index, &p.from, p.x, p.y, p.tol)?;
            Ok(Value::Null)
        }

        // ---- check & build (CPU-bound -> spawn_blocking) ----
        "check_project" => {
            tokio::task::spawn_blocking(move || session.lock_state()?.run("check", &json!({})))
                .await
                .map_err(|e| e.to_string())?
        }
        "build_modules" => {
            tokio::task::spawn_blocking(move || session.lock_state()?.run("build", &json!({})))
                .await
                .map_err(|e| e.to_string())?
        }

        // ---- new project (purely in memory) ----
        "new_project_options" => {
            let app = session.lock_state()?;
            ok(newproject::options_for_examples(
                app.library_data(),
                store.examples_dir(),
                newproject::now(),
            ))
        }
        "create_project" => {
            #[derive(Deserialize)]
            struct Args {
                args: CreateArgs,
            }
            let p: Args = parse(args)?;
            session.stop_sim();
            tokio::task::spawn_blocking(move || {
                let mut app = session.lock_state()?;
                let lib = app.library_data().clone();
                let outcome =
                    newproject::create_in_memory(&mut app, &lib, p.args, store.examples_dir())?;
                Ok(outcome.to_json())
            })
            .await
            .map_err(|e| e.to_string())?
        }

        // ---- simulation ----
        "sim_start" => {
            session.stop_sim();
            let slot = store.try_acquire_sim_slot()?;
            let (project, lib) = {
                let app = session.lock_state()?;
                (app.project_copy()?, app.library_data().clone())
            };
            session.edit_lock.set_sim(true);
            let emit_session = Arc::clone(&session);
            let started = tokio::task::spawn_blocking(move || {
                SimHandle::start(project, lib, move |frame| {
                    if let Ok(val) = serde_json::to_value(frame) {
                        emit_session.emit(SIM_EVENT, val);
                    }
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            let (handle, frame) = match started {
                Ok(s) => s,
                Err(e) => {
                    session.edit_lock.set_sim(false);
                    return Err(e);
                }
            };
            let lease = SimLease::new(handle, Arc::clone(&session.edit_lock), slot);
            *session
                .sim
                .lock()
                .map_err(|_| "Внутренняя ошибка сессии".to_owned())? = Some(lease);
            ok(frame)
        }
        "sim_stop" => {
            session.stop_sim();
            Ok(Value::Null)
        }
        "sim_control" => {
            #[derive(Deserialize)]
            struct Args {
                action: SimAction,
                #[serde(default, rename = "stepMs", alias = "step_ms")]
                step_ms: Option<u32>,
            }
            let p: Args = parse(args)?;
            let guard = session
                .sim
                .lock()
                .map_err(|_| "Внутренняя ошибка сессии".to_owned())?;
            let sim = guard
                .as_ref()
                .ok_or_else(|| "симуляция не запущена".to_owned())?;
            sim.handle().control(p.action, p.step_ms)?;
            Ok(Value::Null)
        }
        "sim_speed" => {
            #[derive(Deserialize)]
            struct Args {
                speed: f64,
            }
            let p: Args = parse(args)?;
            let guard = session
                .sim
                .lock()
                .map_err(|_| "Внутренняя ошибка сессии".to_owned())?;
            let sim = guard
                .as_ref()
                .ok_or_else(|| "симуляция не запущена".to_owned())?;
            sim.handle().speed(p.speed)?;
            Ok(Value::Null)
        }
        "sim_set" => {
            #[derive(Deserialize)]
            struct Args {
                port: String,
                value: Value,
            }
            let p: Args = parse(args)?;
            let guard = session
                .sim
                .lock()
                .map_err(|_| "Внутренняя ошибка сессии".to_owned())?;
            let sim = guard
                .as_ref()
                .ok_or_else(|| "симуляция не запущена".to_owned())?;
            sim.handle().set(p.port, p.value)?;
            Ok(Value::Null)
        }
        "sim_sync" => {
            let guard = session
                .sim
                .lock()
                .map_err(|_| "Внутренняя ошибка сессии".to_owned())?;
            let Some(sim) = guard.as_ref() else {
                return Ok(Value::Null);
            };
            let project = session.lock_state()?.project_copy()?;
            sim.handle().sync(project)?;
            Ok(Value::Null)
        }

        // ---- project & session settings ----
        "project_settings" => ok(session.lock_state()?.project_settings()?),
        "save_project_settings" => {
            #[derive(Deserialize)]
            struct Args {
                settings: ProjectSettings,
            }
            let p: Args = parse(args)?;
            let mut app = session.lock_state()?;
            app.save_project_settings(&p.settings)?;
            ok(app.status())
        }
        "editor_settings" => {
            let s = session
                .settings
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            ok(s)
        }
        "save_editor_settings" => {
            #[derive(Deserialize)]
            struct Args {
                settings: EditorSettings,
            }
            let mut p: Args = parse(args)?;
            // Demo sessions never auto-save to server disk.
            p.settings.autosave_minutes = 0;
            p.settings.wamrc_path.clear();
            if p.settings.language.trim().is_empty() {
                p.settings.language = "ru".to_owned();
            }
            if let Ok(mut guard) = session.settings.lock() {
                *guard = p.settings.clone();
            }
            ok(p.settings)
        }

        // ---- built-in help ----
        "help_pages" => {
            let pages: Vec<Value> = crab_core::help::PAGES
                .iter()
                .map(|(id, text)| {
                    json!({
                        "id": *id,
                        "title": crab_core::help::title(id, text),
                    })
                })
                .collect();
            Ok(Value::Array(pages))
        }
        "help_page" => {
            #[derive(Deserialize)]
            struct Args {
                id: String,
            }
            let p: Args = parse(args)?;
            let lang = session
                .settings
                .lock()
                .map(|s| s.language.clone())
                .unwrap_or_else(|_| "ru".to_owned());
            let md = crab_core::help::page(&lang, &p.id)
                .ok_or_else(|| format!("нет страницы справки «{}»", p.id))?;
            Ok(Value::String(md.to_owned()))
        }

        // ---- boards (read-only in demo) ----
        "board_list" => ok(boards::list(session.lock_state()?.library_data())),
        "board_get" => {
            #[derive(Deserialize)]
            struct Args {
                id: String,
            }
            let p: Args = parse(args)?;
            ok(boards::get(session.lock_state()?.library_data(), &p.id)?)
        }
        "board_chip_pins" => {
            #[derive(Deserialize)]
            struct Args {
                chip: String,
            }
            let p: Args = parse(args)?;
            ok(boards::chip_pins(&p.chip)?)
        }

        // ---- safe no-op / empty answers for desktop environment probes ----
        "list_ports" | "find_boards" => Ok(json!([])),
        "board_ip_usb" | "pick_project_file" | "pick_save_project_file" | "pick_wamrc_file" => {
            Ok(Value::Null)
        }
        "telemetry_consent" => Ok(json!("no")),
        "telemetry_set_consent" | "debug_disconnect" | "monitor_stop" => Ok(Value::Null),
        "telemetry_preview" => Ok(json!({})),

        // ---- sandboxed desktop-only actions ----
        "save_project"
        | "save_project_as"
        | "open_project"
        | "user_library_edit"
        | "project_block_save"
        | "board_save"
        | "board_delete"
        | "register_file_assoc"
        | "upload"
        | "flash_master"
        | "pull_project"
        | "write_net_key"
        | "debug_connect"
        | "debug_set"
        | "debug_set_value"
        | "debug_params"
        | "debug_set_param"
        | "debug_reset_stats"
        | "debug_release"
        | "monitor_start"
        | "monitor_send"
        | "open_board_page" => Err(DEMO_DESKTOP_ONLY.to_owned()),

        other => Err(format!("неизвестная команда «{other}»")),
    }
}
