//! Editor state of the Tauri shell: the open project, its undo history and the block library.
//!
//! The AI command set of `crab-ai` works on this state through [`crab_ai::Context`]: every
//! edit made by a command is one undo step.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crab_core::library::{ParamDef, ParamKind};
use crab_core::panel_element::ElementDef;
use crab_core::LocalValues;
use crab_core::{Block, Library, Project, WireLink};
use crab_schematic::edit;
use crab_schematic::hit::{add_point_index, bus_hit, hit_at, port_at, power_feed, PowerEnd};
use crab_schematic::nets;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::panel::{self, HitJson, PaletteGroupJson, PanelSheet, PanelSheets};
use crate::view::{BlockInfo, LogicView};

/// Most undo steps kept in memory.
const UNDO_LIMIT: usize = 100;

const NO_PROJECT: &str = "Проект не открыт";
const LOCKED_BY_DEBUG: &str = "Правка заблокирована: подключена отладка";
const LOCKED_BY_SIM: &str = "Правка заблокирована: идёт симуляция";

/// Whether the debug link or the PC simulation holds the board's program: then the schema is
/// read-only, so the editor shows what runs. The slots set the flags on start and clear them on
/// every stop (`debug::stop_session`, `sim_stop`, a failed connect).
#[derive(Default)]
pub struct EditLock {
    debug: AtomicBool,
    sim: AtomicBool,
}

impl EditLock {
    pub fn set_debug(&self, on: bool) {
        self.debug.store(on, Ordering::Release);
    }

    pub fn set_sim(&self, on: bool) {
        self.sim.store(on, Ordering::Release);
    }

    /// The reason the schema cannot be edited now, if any.
    pub fn refusal(&self) -> Option<&'static str> {
        if self.debug.load(Ordering::Acquire) {
            Some(LOCKED_BY_DEBUG)
        } else if self.sim.load(Ordering::Acquire) {
            Some(LOCKED_BY_SIM)
        } else {
            None
        }
    }
}

/// State of the open project for the front end.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    /// Full path of the project file; `null` when no project is open.
    pub path: Option<String>,
    /// Name the user sees (file name without the extension).
    pub name: Option<String>,
    /// There are changes that are not saved yet.
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub blocks_count: usize,
    pub errors_count: usize,
    pub version: &'static str,
}

/// Structure of the project for the project tree of the front end.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tree {
    pub name: String,
    /// Board: `fqbn` of the chosen board.
    pub board: String,
    /// Name of the board people read (`ESP32 DevKit`), for «Контроллер: имя (плата)».
    pub board_name: String,
    pub sheets: Vec<SheetItem>,
    /// Blocks with a board pin that take a signal from the pin.
    pub inputs: Vec<PinItem>,
    /// Blocks with a board pin that drive the pin.
    pub outputs: Vec<PinItem>,
    pub variables: Vec<VariableItem>,
    /// Devices of the electrical panel.
    pub panel_devices: Vec<DeviceItem>,
    /// I²C port expanders of the board.
    pub expanders: Vec<ExpanderItem>,
    /// User blocks that came with the project and are not in the user library («Блоки проекта»).
    pub project_blocks: Vec<ProjectBlockItem>,
    /// Arrays of the project («Массивы»).
    pub arrays: Vec<ArrayItem>,
    /// Structures of the project («Структуры»).
    pub structs: Vec<StructItem>,
    /// Network services, MQTT topics and web pages («Сеть»).
    pub network: crate::network::NetworkTree,
    /// UARTs of the chip and the blocks of exchange («UART»).
    pub uart: crate::buses::UartTree,
    /// The shared I2C bus («Шина I2C»).
    pub i2c: crate::buses::I2cTree,
    /// Modbus roles with their devices and tags («Сеть → Modbus»).
    pub modbus: Vec<crate::buses::RoleGroup>,
    /// LoRa blocks («Радио»).
    pub radio: Vec<crate::buses::RoleGroup>,
    /// OLED and LCD displays («Дисплеи»).
    pub displays: Vec<crate::buses::DisplayGroup>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArrayItem {
    #[serde(flatten)]
    pub array: crab_core::arrays::ArrayVar,
    /// A block works on the array (or copies into it); the row shows `[✕]` otherwise.
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StructItem {
    #[serde(flatten)]
    pub structure: crab_core::arrays::StructVar,
    /// A block of the structure stands on a sheet; the row shows `[✕]` otherwise.
    pub placed: bool,
}

/// A change of the arrays and structures (`data_edit`); every change is one undo step.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DataEdit {
    /// Makes an array (`old` absent) or changes the array `old` (a new name renames its blocks).
    SetArray {
        old: Option<String>,
        array: crab_core::arrays::ArrayVar,
    },
    RemoveArray {
        name: String,
    },
    SetStruct {
        old: Option<String>,
        structure: crab_core::arrays::StructVar,
    },
    RemoveStruct {
        name: String,
    },
    /// Puts a block of the structure on a sheet: `struct_pack` (запись) or `struct_unpack` (чтение).
    AddStructBlock {
        kind: String,
        name: String,
        sheet: u32,
        x: f32,
        y: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpanderItem {
    pub id: String,
    /// Chip as the `set_expander` command takes it (`pcf8574`) and as people read it (`PCF8574`).
    pub chip: String,
    pub chip_name: String,
    pub address: u8,
    /// Bus pins; `-1` — the default bus of the board.
    pub sda: i64,
    pub scl: i64,
    pub period: String,
    /// Pins taken by blocks, of all the pins of the chip.
    pub taken: usize,
    pub pins: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectBlockItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub description: String,
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SheetItem {
    pub number: u32,
    /// Name of the sheet, or `Лист N` when it has none.
    pub title: String,
    /// The sheet's own name and comment (may be empty), as in the sheet header of egui.
    pub name: String,
    pub comment: String,
    /// The blocks of the sheet run in a background task (core 0).
    pub background: bool,
    /// The sheet is left out of the check and the build.
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinItem {
    /// Id of the block.
    pub id: String,
    /// Library type of the block (`digital_in`).
    pub kind: String,
    /// Where the block is wired: `GPIO4`, `expander.P3` for a pin of an expander, or
    /// [`NOT_WIRED`].
    pub pin: String,
    /// The pin is set (not -1, e.g. after it was given to another block).
    pub wired: bool,
    /// The block or one of its copies stands on a sheet.
    pub placed: bool,
    /// Type of the main port (`bool`, `int`, `float`, `string`, `any`).
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VariableItem {
    pub name: String,
    /// Type of the variable as written in the project (`bool`, `float`).
    pub ty: String,
    pub description: String,
    /// Some block reads or writes the variable, or binds to it.
    pub used: bool,
    /// Initial value, `null` when none is written.
    pub init: Value,
    /// Kept after power-off.
    pub retain: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceItem {
    pub id: String,
    /// Kind of the device as written in the project (`breaker`).
    pub kind: String,
}

/// Start of the error `save` returns when the project file was changed by another program; the front end matches it.
pub const CHANGED_ON_DISK: &str = "changed-on-disk:";

/// Start of the error `save_as` returns when the target file exists and `overwrite` is off.
pub const ALREADY_EXISTS: &str = "already-exists:";

/// Modification time and length of a project file; `None` for a folder or a missing file.
fn file_stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Open project, undo history and block library.
pub struct AppState {
    project: Option<Project>,
    library: Library,
    library_dir: PathBuf,
    undo: Vec<Project>,
    redo: Vec<Project>,
    dirty: bool,
    /// Counts the edits of the project (AI commands that change it); the front end is told when it moves.
    revision: u64,
    /// Modification time and length of the project file as last read or written here; `None` for a folder project.
    disk_stamp: Option<(std::time::SystemTime, u64)>,
    /// Session folder of the user blocks the open project brought (`packed::add_project_blocks`).
    session_blocks: Option<PathBuf>,
    /// Shared with the debug and simulation slots of the window (see [`EditLock`]).
    edit_lock: Arc<EditLock>,
}

/// Commands of the shared set that flash the board or create library blocks: they run only from
/// the toolbar (own guard, job thread), not through `run_command`, the web page or a batch.
/// The panel commands (`build_panel`, `*_panel_element`) stay: the panel editor calls them, and
/// crab-ai already keeps their files next to the project or in the user library.
const OUTSIDE_PROJECT: [&str; 2] = ["upload", "create_block_type"];

fn refuse_outside(name: &str) -> Result<(), String> {
    if OUTSIDE_PROJECT.contains(&name) {
        return Err(format!(
            "Команда «{name}» здесь недоступна: используйте кнопку на панели инструментов"
        ));
    }
    Ok(())
}

impl AppState {
    /// Empty state with the library found next to the program (see [`find_library`]).
    pub fn new() -> Self {
        let library_dir = find_library().unwrap_or_else(|| PathBuf::from("library"));
        let mut state = Self {
            project: None,
            library: Library::default(),
            library_dir,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            revision: 0,
            disk_stamp: None,
            session_blocks: None,
            edit_lock: Arc::new(EditLock::default()),
        };
        state.reload_library_blocks();
        state
    }

    /// Empty state using an already-loaded library (used by the web demo server to avoid
    /// re-reading the library directory for every guest session).
    pub fn new_with_library(library_dir: PathBuf, library: Library) -> Self {
        Self {
            project: None,
            library,
            library_dir,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            revision: 0,
            disk_stamp: None,
            session_blocks: None,
            edit_lock: Arc::new(EditLock::default()),
        }
    }

    /// The edit lock, for the slots that set it.
    pub fn edit_lock(&self) -> Arc<EditLock> {
        self.edit_lock.clone()
    }

    /// `Err` with the reason while the schema is locked (debug or simulation running).
    pub fn check_editable(&self) -> Result<(), String> {
        match self.edit_lock.refusal() {
            Some(reason) => Err(reason.to_owned()),
            None => Ok(()),
        }
    }

    /// Opens a project file (`.crab`) or a project folder. Unsaved changes of the previous project
    /// are dropped.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        self.check_editable()?;
        let project = Project::load(path).map_err(|e| format!("Не удалось открыть проект: {e}"))?;
        self.attach_project_blocks(path);
        self.project = Some(project);
        self.disk_stamp = file_stamp(path);
        self.undo.clear();
        self.redo.clear();
        self.dirty = false;
        Ok(())
    }

    /// Opens an in-memory project (no disk stamp; used by the web demo server).
    pub fn open_project_obj(&mut self, project: Project) -> Result<(), String> {
        self.check_editable()?;
        self.project = Some(project);
        self.disk_stamp = None;
        self.undo.clear();
        self.redo.clear();
        self.dirty = false;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Opens a `.crab` archive from bytes in memory without writing it to disk.
    pub fn open_archive_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.check_editable()?;
        let clean = name
            .rsplit(['/', '\\'])
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("project.crab");
        let file = if clean.ends_with(".crab") {
            clean.to_owned()
        } else {
            format!("{clean}.crab")
        };
        let mut project = Project::from_archive_bytes(bytes, PathBuf::from(file))
            .map_err(|e| format!("Не удалось открыть файл проекта: {e}"))?;
        project.config.board.port = None;
        self.open_project_obj(project)
    }

    /// Exports the currently open project as `.crab` archive bytes in memory.
    pub fn export_archive_bytes(&self) -> Result<(String, Vec<u8>), String> {
        let project = self.project.as_ref().ok_or(NO_PROJECT)?;
        let bytes = project
            .archive_bytes(&[])
            .map_err(|e| format!("Не удалось упаковать проект: {e}"))?;
        let stem = project
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if project.config.project.name.trim().is_empty() {
                    "project"
                } else {
                    project.config.project.name.trim()
                }
            });
        let filename = format!("{stem}.crab");
        Ok((filename, bytes))
    }

    /// Writes the open project to its file; refused when another program changed the file since
    /// it was opened or saved here (see [`CHANGED_ON_DISK`]).
    pub fn save(&mut self) -> Result<(), String> {
        self.save_with(false)
    }

    /// Like [`save`](Self::save); `force` writes over a file changed on disk.
    pub fn save_with(&mut self, force: bool) -> Result<(), String> {
        let project = self.project.as_ref().ok_or(NO_PROJECT)?;
        if !force && self.disk_stamp.is_some() && file_stamp(&project.path) != self.disk_stamp {
            return Err(format!(
                "{CHANGED_ON_DISK} файл проекта изменён другой программой"
            ));
        }
        self.take_local_values()?;
        let project = self.project.as_ref().ok_or(NO_PROJECT)?;
        project
            .save()
            .map_err(|e| format!("Не удалось сохранить проект: {e}"))?;
        self.disk_stamp = file_stamp(&project.path);
        self.dirty = false;
        Ok(())
    }

    /// Moves Wi-Fi passwords and other `local` values out of the open project into this computer's
    /// store, as the egui editor does: the project file is written without them, and loading to the
    /// board takes them back from the store. The project changes only after the store is written, so
    /// a store that cannot be written refuses the save instead of losing the passwords.
    fn take_local_values(&mut self) -> Result<(), String> {
        let Some(project) = self.project.as_ref() else {
            return Ok(());
        };
        let fail = |e: &dyn std::fmt::Display| format!("Пароли Wi-Fi не сохранены на этом ПК: {e}");
        let mut store = LocalValues::open_default().map_err(|e| fail(&e))?;
        let before = store.clone();
        let mut moved = project.clone();
        let changed = moved.take_local(&self.library, &mut store);
        if store != before {
            store.save().map_err(|e| fail(&e))?;
        }
        if changed {
            self.project = Some(moved);
        }
        Ok(())
    }

    /// Writes the open project to `path` and makes that file the project file. An existing file is
    /// refused unless `overwrite` is set (see [`ALREADY_EXISTS`]); a failed write keeps the current path.
    pub fn save_as(&mut self, path: &Path, overwrite: bool) -> Result<(), String> {
        self.project.as_ref().ok_or(NO_PROJECT)?;
        if !overwrite && path.exists() {
            return Err(format!("{ALREADY_EXISTS} в этом месте уже есть файл"));
        }
        self.take_local_values()?;
        let project = self.project.as_mut().ok_or(NO_PROJECT)?;
        let previous = std::mem::replace(&mut project.path, path.to_owned());
        if let Err(e) = project.save() {
            project.path = previous;
            return Err(format!("Не удалось сохранить проект: {e}"));
        }
        self.disk_stamp = file_stamp(path);
        self.dirty = false;
        Ok(())
    }

    /// Steps back one edit. Returns `false` when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        if self.check_editable().is_err() {
            return false;
        }
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        if let Some(current) = self.project.replace(previous) {
            self.redo.push(current);
        }
        self.dirty = true;
        true
    }

    /// Steps forward one undone edit. Returns `false` when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        if self.check_editable().is_err() {
            return false;
        }
        let Some(next) = self.redo.pop() else {
            return false;
        };
        if let Some(current) = self.project.replace(next) {
            self.push_undo(current);
        }
        self.dirty = true;
        true
    }

    /// Number of edits made to the open project so far (undo and redo are not counted).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The block library (built-in and user blocks and boards), for the new-project window.
    pub fn library_data(&self) -> &Library {
        &self.library
    }

    /// The built-in block library used by this editor and by its upload subprocess.
    pub fn builtin_library_dir(&self) -> &Path {
        &self.library_dir
    }

    /// A change of the sheets (`specs/tauri-ui/sheets.md`), undoable like any edit.
    /// Changes an array or a structure; returns the id of a new block, if one was put on a sheet.
    pub fn data_edit(&mut self, edit: &DataEdit) -> Result<Option<String>, String> {
        use crab_ai::Context;
        self.open_project()?;
        let mut added = None;
        self.edit(&mut |p| {
            let done = match edit {
                DataEdit::SetArray {
                    old: Some(old),
                    array,
                } => p.update_array(old, array.clone()),
                DataEdit::SetArray { old: None, array } => p.add_array(array.clone()),
                DataEdit::RemoveArray { name } => p.remove_array(name),
                DataEdit::SetStruct {
                    old: Some(old),
                    structure,
                } => p.update_struct(old, structure.clone()),
                DataEdit::SetStruct {
                    old: None,
                    structure,
                } => p.add_struct(structure.clone()),
                DataEdit::RemoveStruct { name } => p.remove_struct(name),
                DataEdit::AddStructBlock {
                    kind,
                    name,
                    sheet,
                    x,
                    y,
                } => p
                    .add_struct_block(kind, name, crab_core::BlockPos::from_f32(*sheet, *x, *y))
                    .map(|id| added = Some(id)),
            };
            done.map_err(|e| e.to_string())
        })?;
        Ok(added)
    }

    /// Turns a network service on or off, or adds an MQTT topic; one undo step.
    pub fn service_edit(&mut self, edit: &crate::network::ServiceEdit) -> Result<(), String> {
        use crab_ai::Context;
        self.open_project()?;
        let lib = self.library.clone();
        self.edit(&mut |p| crate::network::apply(p, &lib, edit))
    }

    /// Changes UARTs, Modbus and radio blocks of the tree; one undo step.
    pub fn bus_edit(&mut self, edit: &crate::buses::BusEdit) -> Result<(), String> {
        use crab_ai::Context;
        self.open_project()?;
        let lib = self.library.clone();
        self.edit(&mut |p| crate::buses::apply(p, &lib, edit))
    }

    pub fn sheet_edit(&mut self, edit: &SheetEdit) -> Result<(), String> {
        use crab_ai::Context;
        self.open_project()?;
        self.edit(&mut |p| {
            match edit {
                SheetEdit::SetInfo {
                    number,
                    name,
                    comment,
                    background,
                    disabled,
                } => {
                    // The period of a background sheet is kept: the window does not show it.
                    let period = p.layout.sheet(*number).map_or(0, |s| s.period);
                    p.set_sheet_info(crab_core::SheetInfo {
                        number: *number,
                        name: name.trim().to_owned(),
                        comment: comment.trim().to_owned(),
                        background: *background,
                        period,
                        disabled: *disabled,
                    });
                }
                SheetEdit::Swap { a, b } => p.swap_sheets(*a, *b),
                SheetEdit::Delete { number } => {
                    p.delete_sheet(*number).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })
    }

    /// The library panel as in the egui editor (`libview`), for the board of the open project.
    pub fn library_view(&self) -> crate::libview::LibraryView {
        let model = self
            .project
            .as_ref()
            .and_then(|p| p.config.board.model.as_deref());
        crate::libview::view(&self.library, model, &self.user_library_dir())
    }

    /// Folder of the user blocks: `user_library/` next to the built-in library.
    pub fn user_library_dir(&self) -> PathBuf {
        crab_core::user_library_dir(&self.library_dir)
    }

    /// Reads the library again after a change of `user_library/`.
    pub fn reload_library(&mut self) {
        self.library = match Library::load_with_user(&self.library_dir) {
            Ok((library, _errors)) => library,
            Err(_) => Library::default(),
        };
    }

    /// A copy of the open project, so a long job (upload, flashing) runs without the state lock.
    pub fn project_copy(&self) -> Result<Project, String> {
        self.open_project().cloned()
    }

    /// The sheets of the open panel, see [`crate::panel::sheets`].
    pub fn panel_sheets(&self) -> Result<PanelSheets, String> {
        panel::sheets(self.open_project()?, &self.library)
    }

    /// One sheet of the open panel, see [`crate::panel::sheet`].
    pub fn panel_sheet(&self, index: usize) -> Result<PanelSheet, String> {
        panel::sheet(self.open_project()?, &self.library, index)
    }

    pub fn status(&self) -> Status {
        let blocks_count = self.project.as_ref().map_or(0, |p| p.logic.blocks.len());
        let errors_count = self.project.as_ref().map_or(0, |p| {
            crab_core::check::check_project(p, &self.library)
                .errors()
                .count()
        });
        Status {
            path: self.project.as_ref().map(|p| p.path.display().to_string()),
            name: self.project.as_ref().map(Project::display_name),
            dirty: self.dirty,
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            blocks_count,
            errors_count,
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    /// Blocks of the logic sheets with their ports and sizes, for the logic canvas.
    pub fn logic_view(&self) -> Result<LogicView, String> {
        Ok(crate::view::logic_view(self.open_project()?, &self.library))
    }

    /// Widgets of the web page (`screen` false) or of the screens that a card can show.
    pub fn widget_choices(&self, screen: bool) -> Result<Vec<crate::view::WidgetChoice>, String> {
        let kind = if screen { "disp_value" } else { "web_value" };
        Ok(crate::view::widget_choices(
            self.open_project()?,
            &self.library,
            kind,
        ))
    }

    /// Properties of one block, for the properties dialog.
    pub fn block_info(&self, id: &str) -> Result<BlockInfo, String> {
        crate::view::block_info(self.open_project()?, &self.library, id)
    }

    /// Serializes the selected logic blocks and their links to clipboard text.
    pub fn logic_copy(&self, ids: &[String]) -> Result<String, String> {
        Ok(self.open_project()?.copy_fragment(ids).to_clipboard())
    }

    /// Pastes a clipboard fragment onto `sheet` at `(x, y)` in one undoable step.
    pub fn logic_paste(
        &mut self,
        text: &str,
        sheet: u32,
        x: f32,
        y: f32,
    ) -> Result<Vec<String>, String> {
        let Some(frag) = crab_core::Fragment::from_clipboard(text) else {
            return Ok(Vec::new());
        };
        use crab_ai::Context;
        self.open_project()?;
        let lib = self.library.clone();
        let mut ids = Vec::new();
        self.edit(&mut |p| {
            ids = p
                .paste_fragment(&lib, &frag, crab_core::BlockPos::from_f32(sheet, x, y))
                .map_err(|e| e.to_string())?;
            Ok(())
        })?;
        Ok(ids)
    }

    /// Editable settings of the open project.
    pub fn project_settings(&self) -> Result<crate::settings::ProjectSettings, String> {
        Ok(crate::settings::project_settings(self.open_project()?))
    }

    /// Applies `next` to the open project as a single undoable edit.
    pub fn save_project_settings(
        &mut self,
        next: &crate::settings::ProjectSettings,
    ) -> Result<(), String> {
        use crab_ai::Context;
        self.open_project()?;
        self.edit(&mut |p| crate::settings::apply_project_settings(p, next))
    }

    pub fn tree(&self) -> Result<Tree, String> {
        let project = self.open_project()?;
        let lib = &self.library;
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        // Copies of a tag share its row, so they are skipped; device blocks have no board pin.
        for block in project
            .logic
            .blocks
            .iter()
            .filter(|b| b.tag.is_none() && !crab_core::project::is_device_kind(&b.kind))
        {
            let Some(def) = lib.resolve(&project.logic, block) else {
                continue;
            };
            let Some(pin_param) = def.def.params.iter().find(|p| p.kind == ParamKind::Pin) else {
                continue;
            };
            // The main port: the first output of an input block, the first input of an output block.
            let is_output = def.def.outputs.is_empty();
            let main_port = if is_output {
                def.def.inputs.first()
            } else {
                def.def.outputs.first()
            };
            let item = PinItem {
                id: block.id.clone(),
                kind: block.kind.clone(),
                pin: pin_text(block, pin_param),
                wired: pin_wired(block, pin_param),
                placed: std::iter::once(block.id.as_str())
                    .chain(project.logic.tag_copies(&block.id))
                    .any(|id| project.layout.blocks.contains_key(id)),
                ty: main_port.map_or_else(|| "any".to_owned(), |port| enum_text(&port.ty)),
            };
            if is_output {
                outputs.push(item);
            } else {
                inputs.push(item);
            }
        }

        let uses = crab_core::expander::expander_uses(&project.logic, lib);
        let expanders = project
            .logic
            .expanders
            .iter()
            .map(|e| ExpanderItem {
                id: e.id.clone(),
                chip: enum_text(&e.chip),
                chip_name: e.chip.name().to_owned(),
                address: e.address,
                sda: e.sda,
                scl: e.scl,
                period: e.period.clone(),
                taken: uses.iter().filter(|u| u.expander == e.id).count(),
                pins: e.chip.pins(),
            })
            .collect();
        let mut project_blocks: Vec<ProjectBlockItem> = lib
            .project_blocks()
            .map(|b| ProjectBlockItem {
                kind: b.def.info.kind.clone(),
                name: b.def.info.name.clone(),
                description: b.def.info.description.clone(),
                group: b.def.info.group.clone(),
            })
            .collect();
        project_blocks.sort_by(|a, b| a.name.cmp(&b.name));
        let arrays = project
            .logic
            .arrays
            .iter()
            .map(|a| ArrayItem {
                array: a.clone(),
                used: array_used(&project.logic, &a.name),
            })
            .collect();
        let structs = project
            .logic
            .structs
            .iter()
            .map(|st| StructItem {
                structure: st.clone(),
                placed: project.logic.blocks.iter().any(|b| {
                    crab_core::struct_blocks::struct_name(b) == Some(st.name.as_str())
                        && project.layout.blocks.contains_key(&b.id)
                }),
            })
            .collect();

        Ok(Tree {
            name: project.display_name(),
            board: project.config.board.fqbn.clone(),
            board_name: board_name(project, lib),
            expanders,
            project_blocks,
            arrays,
            structs,
            network: crate::network::tree(project, lib),
            uart: crate::buses::uart_tree(project, lib),
            i2c: crate::buses::i2c_tree(project, lib),
            modbus: crate::buses::modbus_tree(project, lib),
            radio: crate::buses::radio_tree(project),
            displays: crate::buses::displays_tree(project, lib),
            sheets: sheet_items(project),
            inputs,
            outputs,
            variables: project
                .logic
                .vars
                .iter()
                .map(|v| VariableItem {
                    name: v.name.clone(),
                    ty: enum_text(&v.ty),
                    description: v.description.clone(),
                    used: variable_used(&project.logic, &v.name),
                    init: v.init.as_ref().map_or(Value::Null, |init| {
                        serde_json::to_value(init).unwrap_or(Value::Null)
                    }),
                    retain: v.retain,
                })
                .collect(),
            panel_devices: project
                .panel
                .devices
                .iter()
                .map(|d| DeviceItem {
                    id: d.id.clone(),
                    kind: enum_text(&d.kind),
                })
                .collect(),
        })
    }

    /// Runs one AI command (the same set the chat and the MCP server use).
    pub fn run(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        refuse_outside(name)?;
        self.open_project()?;
        crab_ai::call(self, name, args)
    }

    /// Runs commands in order as one undo step; on an error the project, the undo and redo
    /// stacks and the dirty flag are put back as they were.
    pub fn run_batch(&mut self, cmds: &[(String, Value)]) -> Result<Vec<Value>, String> {
        for (name, _) in cmds {
            refuse_outside(name)?;
        }
        self.check_editable()?;
        let before = self.open_project()?.clone();
        let saved = (
            self.undo.clone(),
            self.redo.clone(),
            self.dirty,
            self.revision,
        );
        let mut results = Vec::with_capacity(cmds.len());
        for (n, (name, args)) in cmds.iter().enumerate() {
            match crab_ai::call(self, name, args) {
                Ok(v) => results.push(v),
                Err(e) => {
                    self.project = Some(before);
                    (self.undo, self.redo, self.dirty, self.revision) = saved;
                    return Err(format!("команда {} «{name}»: {e}", n + 1));
                }
            }
        }
        if self.undo.len() > saved.0.len() || self.revision != saved.3 {
            // Collapse the steps of the batch into one: the state before the first edit.
            self.undo = saved.0;
            self.push_undo(before);
        }
        Ok(results)
    }

    fn open_project(&self) -> Result<&Project, String> {
        self.project.as_ref().ok_or_else(|| NO_PROJECT.to_owned())
    }

    fn push_undo(&mut self, project: Project) {
        self.undo.push(project);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }

    fn reload_library_blocks(&mut self) {
        // Problems of single blocks do not stop the editor; they are skipped as in the editor.
        self.library = match Library::load_with_user(&self.library_dir) {
            Ok((library, _errors)) => library,
            Err(_) => Library::default(),
        };
        if let Some(session) = &self.session_blocks {
            let _ = self.library.add_project_dir(session);
        }
    }

    /// Loads the user blocks the project brings and the library lacks into a session folder, as
    /// the egui editor does: they work while the project is open and show in «Блоки проекта».
    fn attach_project_blocks(&mut self, path: &Path) {
        if let Some(old) = self.session_blocks.take() {
            let _ = std::fs::remove_dir_all(old);
            self.reload_library_blocks();
        }
        let session = std::env::temp_dir()
            .join("crablogic_tauri_project_blocks")
            .join(std::process::id().to_string());
        let (written, _errors) =
            crab_core::packed::add_project_blocks(path, &session, &mut self.library);
        if !written.is_empty() {
            self.session_blocks = Some(session);
        }
    }

    /// Saves a block of «Блоки проекта» into the user library; it stays after the project closes.
    pub fn save_project_block(&mut self, kind: &str) -> Result<(), String> {
        let block = self
            .library
            .get(kind)
            .filter(|_| self.library.is_project(kind))
            .ok_or_else(|| format!("«{kind}» — не блок проекта"))?;
        let (from, group) = (block.dir.clone(), block.def.info.group.clone());
        crab_core::packed::save_block_to_library(&from, &self.user_library_dir(), &group)
            .map_err(|e| format!("Блок «{kind}» не сохранён в библиотеку: {e}"))?;
        let _ = std::fs::remove_dir_all(&from);
        self.reload_library_blocks();
        Ok(())
    }
}

/// A change of the logic sheets (`sheet_edit`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SheetEdit {
    SetInfo {
        number: u32,
        name: String,
        comment: String,
        background: bool,
        disabled: bool,
    },
    Swap {
        a: u32,
        b: u32,
    },
    Delete {
        number: u32,
    },
}

/// A change of the manual layout of the panel made on a sheet (`panel_layout_edit`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PanelEdit {
    /// The symbol, the text, the rows or the supply line `key` moved by `(dx, dy)`, along the axes
    /// it can move (`edit::move_axes`).
    Move { key: String, dx: f32, dy: f32 },
    /// Every item of `keys` moved by `(dx, dy)` as `Move` does, in one undo step.
    MoveMany { keys: Vec<String>, dx: f32, dy: f32 },
    /// A break point added to the wire `key` at `(x, y)` on the sheet `index`; its place in the
    /// wire is worked out from the route drawn now.
    AddPoint {
        index: usize,
        key: String,
        x: f32,
        y: f32,
    },
    /// The break point `point` (from the start of the wire `key`) moved to `(x, y)`.
    MovePoint {
        key: String,
        point: usize,
        x: f32,
        y: f32,
    },
    /// The break point `point` of the wire `key` removed.
    RemovePoint { key: String, point: usize },
    /// The automatic place of `key` is back: its offset and its break points.
    Reset { key: String },
    /// The text or the label `key` turned `turn` quarter turns counter-clockwise (0..=3, each 90°)
    /// and drawn at the font size `size` (0 as drawn); its offset stays.
    LabelStyle { key: String, turn: u8, size: f32 },
    /// The supply line `k` of the power sheet `index` carried on to the document sheet `to`; without
    /// `k` the whole sheet. `None` takes the setting back.
    BusTo {
        index: usize,
        #[serde(default)]
        k: Option<usize>,
        #[serde(default)]
        to: Option<usize>,
    },
    /// The rows of the supply line device `device` carried on to the document sheet `to`; `None`
    /// takes the setting back.
    LineTo {
        device: String,
        #[serde(default)]
        to: Option<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PanelSheetEdit {
    AddFree,
    DeleteFree { index: usize },
}

impl AppState {
    /// Gives a panel with no drawing sheets its first free sheet (`Схема 1`). One undo step.
    pub fn ensure_free_sheet(&mut self) -> Result<(), String> {
        if !panel::build(self.open_project()?, &self.library)?
            .sheets
            .is_empty()
        {
            return Ok(());
        }
        self.edit_project(|project| {
            project
                .panel_layout
                .set_caption(crab_core::SheetId::Free(0), "Схема 1");
            Ok(())
        })
    }

    pub fn panel_sheet_edit(&mut self, edit: PanelSheetEdit) -> Result<(), String> {
        self.open_project()?;
        self.edit_project(|project| {
            match edit {
                PanelSheetEdit::AddFree => {
                    let next = project
                        .panel_layout
                        .captions
                        .keys()
                        .filter_map(|key| key.strip_prefix("free:")?.parse::<usize>().ok())
                        .max()
                        .map_or(0, |n| n + 1);
                    project.panel_layout.set_caption(
                        crab_core::SheetId::Free(next),
                        &format!("Схема {}", next + 1),
                    );
                }
                PanelSheetEdit::DeleteFree { index } => {
                    project.panel_layout.remove_free_sheet(index);
                }
            }
            Ok(())
        })
    }
}

impl AppState {
    /// The elements the modules of the palette are made from, as the editor finds them: the copies
    /// kept in the project first, then the user's library and the built-in one (the first one with
    /// an id wins).
    pub fn panel_elements(&self) -> Vec<ElementDef> {
        let mut found: Vec<ElementDef> = self
            .project
            .as_ref()
            .map_or_else(Vec::new, |p| p.panel.elements.clone());
        let roots = [
            crab_core::user_library_dir(&self.library_dir),
            self.library_dir.clone(),
        ];
        for root in roots {
            for element in crab_core::panel_element::load_elements(&root).0 {
                if !found.iter().any(|e| e.id == element.id) {
                    found.push(element);
                }
            }
        }
        found
    }

    /// What a press on the sheet `index` grabs, see [`hit_at`].
    pub fn panel_hit(
        &self,
        index: usize,
        x: f32,
        y: f32,
        tol: f32,
        shift: bool,
    ) -> Result<Option<HitJson>, String> {
        let project = self.open_project()?;
        let doc = panel::build(project, &self.library)?;
        if index >= doc.sheets.len() {
            return Err(format!("Нет листа {index}"));
        }
        Ok(hit_at(&doc, index, &project.panel, x, y, tol, shift).and_then(panel::hit_json))
    }

    /// The devices and wires a rubber-band frame from `(x0, y0)` to `(x1, y1)` takes on the sheet
    /// `index`, see [`panel::group`].
    pub fn panel_group(
        &self,
        index: usize,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    ) -> Result<panel::PanelGroup, String> {
        let project = self.open_project()?;
        let doc = panel::build(project, &self.library)?;
        let sheet = doc
            .sheets
            .get(index)
            .ok_or_else(|| format!("Нет листа {index}"))?;
        Ok(panel::group(sheet, x0, y0, x1, y1))
    }

    /// The palette of the panel, see [`panel::palette`].
    pub fn panel_palette(&self) -> Result<Vec<PaletteGroupJson>, String> {
        let project = self.open_project()?;
        Ok(panel::palette(project, &self.panel_elements()))
    }

    /// Drops the palette entry `palette_id` on the sheet `index` at `(x, y)`, as the editor drops it
    /// (`edit::drop_palette`). One undo step. Returns the designation of the new device.
    pub fn panel_drop(
        &mut self,
        palette_id: &str,
        index: usize,
        x: f32,
        y: f32,
    ) -> Result<String, String> {
        // A panel with no sheets gets a first free sheet, so a palette element can be dropped.
        if panel::build(self.open_project()?, &self.library)?
            .sheets
            .is_empty()
        {
            self.ensure_free_sheet()?;
        }
        let (doc, elements, entry) = {
            let project = self.open_project()?;
            let doc = panel::build(project, &self.library)?;
            if index >= doc.sheets.len() {
                return Err(format!("Нет листа {index}"));
            }
            let elements = self.panel_elements();
            let entry = edit::palette(&elements)
                .into_iter()
                .flat_map(|(_, entries)| entries)
                .find(|e| e.id == palette_id)
                .ok_or_else(|| format!("Нет элемента «{palette_id}» в палитре"))?;
            (doc, elements, entry)
        };
        let mut id = String::new();
        self.edit_project(|project| {
            id = edit::drop_palette(project, &elements, &entry, &doc, index, (x, y))?;
            Ok(())
        })?;
        Ok(id)
    }

    /// Pastes copies of the devices `devices` on the sheet `index` (`specs/panel-copy-paste`). A copy
    /// of a device on the sheet is moved by `(dx, dy)`; a device on another sheet is copied to
    /// `index` at its own place. One undo step. Returns the new designations.
    pub fn panel_paste(
        &mut self,
        devices: &[String],
        index: usize,
        dx: f32,
        dy: f32,
    ) -> Result<Vec<String>, String> {
        let doc = panel::build(self.open_project()?, &self.library)?;
        if index >= doc.sheets.len() {
            return Err(format!("Нет листа {index}"));
        }
        let (onto, number, _) = edit::drop_target(&doc, index, (0.0, 0.0));
        let mut ids = Vec::new();
        self.edit_project(|project| {
            ids = crab_core::copy_devices_on(project, devices, (dx, dy), Some(onto), number)?;
            Ok(())
        })?;
        Ok(ids)
    }

    /// Connects the terminal `from` (`K1:A1`) to what a wire released at `(x, y)` on the sheet
    /// `index` ends on, as the editor does on release (`canvas.rs`, `Drag::Link`): a switching pole
    /// on a supply line or on the load side of another device feeds the device («Питается от»); a
    /// free terminal joins a supply line (`bus:<line>`) or another terminal. One undo step; nothing
    /// changes when the wire ends nowhere.
    pub fn panel_connect(
        &mut self,
        index: usize,
        from: &str,
        x: f32,
        y: f32,
        tol: f32,
    ) -> Result<(), String> {
        let (from_dev, from_term) = from
            .split_once(':')
            .filter(|(d, t)| !d.is_empty() && !t.is_empty())
            .ok_or_else(|| format!("вывод «{from}»: нужен вид устройство:вывод, например K1:A2"))?;
        let project = self.open_project()?;
        let doc = panel::build(project, &self.library)?;
        let sheet = doc
            .sheets
            .get(index)
            .ok_or_else(|| format!("Нет листа {index}"))?;
        // The terminal the wire started from is not its own end.
        let target = port_at(sheet, &project.panel, (x, y), tol).filter(|(device, terminal, _)| {
            (device.as_str(), terminal.as_str()) != (from_dev, from_term)
        });
        let bus = bus_hit(sheet, (x, y), tol).filter(|_| target.is_none());
        let end = match (&target, &bus) {
            (Some((device, terminal, _)), _) => Some(PowerEnd::Pin(device, terminal)),
            (None, Some(_)) => Some(PowerEnd::Bus),
            (None, None) => None,
        };
        let feed = end.and_then(|end| power_feed(&project.panel, (from_dev, from_term), end));
        let link = match (&feed, &target, &bus) {
            (Some(_), _, _) => None,
            (None, None, Some((_, k))) => {
                nets::mains(project.panel.supply)
                    .get(*k)
                    .map(|line| WireLink {
                        from: from.to_owned(),
                        to: format!("bus:{line}"),
                    })
            }
            (None, Some((device, terminal, _)), None) => Some(WireLink {
                from: from.to_owned(),
                to: format!("{device}:{terminal}"),
            }),
            (None, _, _) => None,
        };
        if feed.is_none() && link.is_none() {
            return Err("Провод не попал ни на вывод, ни на линию питания".to_owned());
        }
        let before_origins = if feed.is_some() {
            edit::symbol_origins(sheet)
        } else {
            Vec::new()
        };
        let sheet_id = sheet.id;
        let lib = self.library.clone();
        self.edit_project(|project| {
            if let Some((device, parent)) = &feed {
                project.panel.feed_from(device, parent.as_deref())?;
                if let Some((_, k)) = bus {
                    edit::set_bus_phase(&mut project.panel, device, k);
                }
                edit::keep_sheet_places(project, &lib, sheet_id, &before_origins);
            } else if let Some(link) = &link {
                if !project.panel.links.contains(link) {
                    project.panel.links.push(link.clone());
                }
            }
            Ok(())
        })
    }

    /// Moves, adds or removes break points, resets or moves a part of the manual layout. One undo
    /// step.
    pub fn panel_layout_edit(&mut self, change: PanelEdit) -> Result<(), String> {
        // The place of a new point is worked out on the sheet as it is drawn now.
        let point = match &change {
            PanelEdit::AddPoint { index, key, x, y } => {
                let doc = panel::build(self.open_project()?, &self.library)?;
                doc.sheets
                    .get(*index)
                    .map(|sheet| add_point_index(sheet, key, (*x, *y)))
            }
            _ => None,
        };
        self.open_project()?;
        self.edit_project(|project| {
            let layout = &mut project.panel_layout;
            match &change {
                // No such sheet: nothing is added.
                PanelEdit::AddPoint { key, x, y, .. } => {
                    if let Some(i) = point {
                        layout.add_wire_point(key, i, (*x, *y));
                    }
                }
                PanelEdit::MovePoint { key, point, x, y } => {
                    layout.move_wire_point(key, *point, (*x, *y))
                }
                PanelEdit::RemovePoint { key, point } => layout.remove_wire_point(key, *point),
                PanelEdit::Move { key, dx, dy } => {
                    let (x, y) = edit::moved_shift(layout, key, *dx, *dy);
                    layout.set_shift(key, x, y);
                }
                PanelEdit::MoveMany { keys, dx, dy } => {
                    for key in keys {
                        let (x, y) = edit::moved_shift(layout, key, *dx, *dy);
                        layout.set_shift(key, x, y);
                    }
                }
                PanelEdit::Reset { key } => edit::reset_layout(layout, key),
                PanelEdit::LabelStyle { key, turn, size } => {
                    layout.set_label_style(key, *turn, *size)
                }
                PanelEdit::BusTo { index, k, to } => match k {
                    Some(k) => layout.set_bus_line_to(*index, *k, *to),
                    None => layout.set_bus_to(*index, *to),
                },
                PanelEdit::LineTo { device, to } => layout.set_line_to(device, *to),
            }
            Ok(())
        })
    }

    /// Deletes the wire `key`: a wire drawn by hand is removed, an automatic one is cut. One undo
    /// step.
    pub fn panel_delete_wire(&mut self, key: &str) -> Result<(), String> {
        self.open_project()?;
        self.edit_project(|project| {
            edit::delete_wire(&mut project.panel, key);
            Ok(())
        })
    }

    /// Edits the open project through the shared edit path (one undo step).
    fn edit_project(
        &mut self,
        mut change: impl FnMut(&mut Project) -> Result<(), String>,
    ) -> Result<(), String> {
        crab_ai::Context::edit(self, &mut change)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl crab_ai::Context for AppState {
    fn project(&self) -> &Project {
        // `run` checks that a project is open before any command reaches this trait.
        self.project
            .as_ref()
            .expect("команды ИИ запускаются только при открытом проекте")
    }

    fn library(&self) -> &Library {
        &self.library
    }

    fn library_dir(&self) -> PathBuf {
        crab_core::user_library_dir(&self.library_dir)
    }

    fn edit(
        &mut self,
        edit: &mut dyn FnMut(&mut Project) -> Result<(), String>,
    ) -> Result<(), String> {
        // The single choke point of schema edits: every edit command ends here.
        self.check_editable()?;
        let current = self.project.as_ref().ok_or(NO_PROJECT)?;
        let mut next = current.clone();
        edit(&mut next)?;
        // The old project goes to the undo stack; the edit is final, so redo is cleared.
        let previous = self.project.replace(next).ok_or(NO_PROJECT)?;
        self.push_undo(previous);
        self.redo.clear();
        self.dirty = true;
        self.revision += 1;
        Ok(())
    }

    fn upload_modules(&mut self, port: Option<String>, debug: bool) -> Result<String, String> {
        // Uploads the project file as saved on disk, like the command line does: unsaved
        // edits are saved first.
        if self.status().dirty {
            self.save()?;
        }
        crab_ai::upload_project(self.open_project()?, port, debug)
    }

    fn live_values(&mut self) -> Result<Vec<(String, String, bool)>, String> {
        crab_ai::read_live_values(self.open_project()?, &self.library)
    }

    fn reload_library(&mut self) -> Result<(), String> {
        self.reload_library_blocks();
        Ok(())
    }
}

/// Sheets of the project: the ones with a name from the layout, plus every sheet a block stands
/// on. A sheet without a name is called `Лист N`.
pub(crate) fn sheet_items(project: &Project) -> Vec<SheetItem> {
    let mut numbers: Vec<u32> = project
        .layout
        .sheets
        .iter()
        .map(|s| s.number)
        .chain(project.layout.blocks.values().map(|b| b.sheet))
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
        .into_iter()
        .map(|number| {
            let info = project.layout.sheet(number);
            let name = info.map(|s| s.name.clone()).unwrap_or_default();
            let title = if name.is_empty() {
                format!("Лист {number}")
            } else {
                name.clone()
            };
            SheetItem {
                number,
                title,
                name,
                comment: info.map(|s| s.comment.clone()).unwrap_or_default(),
                background: info.is_some_and(|s| s.background),
                disabled: info.is_some_and(|s| s.disabled),
            }
        })
        .collect()
}

/// Name of the board people read: its model (built-in or the user's), a known ESP32 board
/// name by FQBN (as in `crab-editor/src/boardcfg.rs`), else the last part of the FQBN.
fn board_name(project: &Project, lib: &Library) -> String {
    let board = &project.config.board;
    let fqbn = board.fqbn.as_str();
    if let Some(m) = board
        .model
        .as_deref()
        .and_then(crab_core::pins::BoardModel::find)
    {
        if m.fqbn == fqbn {
            return m.name.to_owned();
        }
    }
    if let Some(b) = board
        .model
        .as_deref()
        .and_then(|id| lib.boards().get(id))
        .filter(|b| b.def.info.fqbn == fqbn)
    {
        return b.def.info.name.clone();
    }
    match fqbn {
        "esp32:esp32:esp32" => "ESP32 Dev Module".to_owned(),
        "esp32:esp32:esp32s2" => "ESP32-S2 Dev Module".to_owned(),
        "esp32:esp32:esp32s3" => "ESP32-S3 Dev Module".to_owned(),
        "esp32:esp32:esp32c6" => "ESP32-C6 Dev Module".to_owned(),
        "esp32:esp32:esp32c3" => "ESP32-C3 Dev Module".to_owned(),
        "esp32:esp32:esp32doit-devkit-v1" => "DOIT ESP32 DEVKIT V1".to_owned(),
        "esp32:esp32:nodemcu-32s" => "NodeMCU-32S".to_owned(),
        "esp32:esp32:lolin32" => "WEMOS LOLIN32".to_owned(),
        _ => fqbn.rsplit(':').next().unwrap_or(fqbn).to_owned(),
    }
}

/// The text of a pin that is not set.
pub(crate) const NOT_WIRED: &str = "не подключён";

/// Whether the pin parameter holds a pin (-1 is "not used").
fn pin_wired(block: &Block, pin_param: &ParamDef) -> bool {
    !matches!(block.params.get(&pin_param.name), Some(crab_core::ParamValue::Int(n)) if *n < 0)
}

/// Where a block with a pin parameter is wired: `GPIO4`, `expander.P3` for a pin of an
/// expander, or [`NOT_WIRED`].
pub(crate) fn pin_text(block: &Block, pin_param: &ParamDef) -> String {
    if !pin_wired(block, pin_param) {
        return NOT_WIRED.to_owned();
    }
    let number = block
        .params
        .get(&pin_param.name)
        .map_or_else(|| "?".to_owned(), ToString::to_string);
    match &block.expander {
        Some(expander) => format!("{expander}.P{number}"),
        None => format!("GPIO{number}"),
    }
}

/// Whether a block reads or writes the variable `name`, or binds to it (same rule as the check).
/// Whether a block names the array: as its array, or as the destination of a copy.
fn array_used(logic: &crab_core::Logic, array: &str) -> bool {
    use crab_core::array_blocks::{array_name, ArrayOp, DEST_PARAM};
    logic.blocks.iter().any(|b| {
        array_name(b) == Some(array)
            || (ArrayOp::from_kind(&b.kind) == Some(ArrayOp::Copy)
                && matches!(b.params.get(DEST_PARAM), Some(crab_core::ParamValue::Text(d)) if d == array))
    })
}

fn variable_used(logic: &crab_core::Logic, name: &str) -> bool {
    logic
        .blocks
        .iter()
        .any(|b| b.var_name() == Some(name) || b.bound.values().any(|v| v == name))
}

/// Text of a value that serializes as a string (enum variants in snake_case).
fn enum_text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => text,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

/// Finds the `library` folder: the `CRAB_LIBRARY` variable first, then the folders above the
/// current directory and above the program, nearest first. Project folders with their own blocks
/// are skipped.
pub fn find_library() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CRAB_LIBRARY") {
        return Some(PathBuf::from(dir));
    }
    let starts = [
        std::env::current_dir().ok(),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf)),
    ];
    starts
        .into_iter()
        .flatten()
        .flat_map(|s| s.ancestors().map(|a| a.join("library")).collect::<Vec<_>>())
        .find(|d| d.is_dir() && crab_core::library::holds_blocks(d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pump_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump")
    }

    fn open_pump() -> AppState {
        let mut state = AppState::new();
        state.open(&pump_path()).expect("examples/pump opens");
        state
    }

    /// Copy of the open project; the tests compare projects, not the state.
    fn current(state: &AppState) -> Project {
        state.project.clone().expect("a project is open")
    }

    #[test]
    fn sheets_are_named_swapped_deleted_and_undone() {
        let mut state = open_pump();
        let before = current(&state);
        let info = |name: &str| SheetEdit::SetInfo {
            number: 1,
            name: name.to_owned(),
            comment: "ввод".to_owned(),
            background: true,
            disabled: false,
        };
        state.sheet_edit(&info("Главная")).expect("set info");
        let sheet = sheet_items(&current(&state))
            .into_iter()
            .find(|s| s.number == 1)
            .expect("sheet 1");
        assert_eq!(
            (
                sheet.name.as_str(),
                sheet.comment.as_str(),
                sheet.background
            ),
            ("Главная", "ввод", true)
        );
        let on_first = |p: &Project| p.layout.blocks.values().filter(|b| b.sheet == 1).count();
        let first = on_first(&current(&state));
        state
            .sheet_edit(&SheetEdit::Swap { a: 1, b: 2 })
            .expect("swap");
        assert_eq!(
            current(&state).layout.sheet(2).map(|s| s.name.as_str()),
            Some("Главная")
        );
        state
            .sheet_edit(&SheetEdit::Delete { number: 2 })
            .expect("delete");
        assert!(current(&state).layout.blocks.values().all(|b| b.sheet != 2));
        assert!(first > 0);
        for _ in 0..3 {
            assert!(state.undo());
        }
        assert_eq!(current(&state), before);
    }

    fn temp_file(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crab-tauri-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("saved.crab")
    }

    /// The sheet and key of the first wire drawn in the open project.
    fn first_wire(state: &AppState) -> (usize, String) {
        (0..12)
            .find_map(|index| {
                let sheet = state.panel_sheet(index).ok()?;
                let item = sheet.items.iter().find(|item| item.kind == "wire")?;
                Some((index, item.key.clone()?))
            })
            .expect("a wire")
    }

    #[test]
    fn wire_points_are_added_moved_removed_and_undone() {
        let mut state = open_pump();
        let (sheet, key) = first_wire(&state);
        let points = |state: &AppState| current(state).panel_layout.wire_points(&key).to_vec();
        let add = |x: f32, y: f32| PanelEdit::AddPoint {
            index: sheet,
            key: key.clone(),
            x,
            y,
        };

        state
            .panel_layout_edit(add(10.0, 20.0))
            .expect("point added");
        assert_eq!(points(&state).len(), 1);
        state
            .panel_layout_edit(PanelEdit::MovePoint {
                key: key.clone(),
                point: 0,
                x: 40.0,
                y: 80.0,
            })
            .expect("point moved");
        assert_eq!(points(&state), vec![(40.0, 80.0)]);
        state
            .panel_layout_edit(PanelEdit::RemovePoint {
                key: key.clone(),
                point: 0,
            })
            .expect("point removed");
        assert!(points(&state).is_empty());

        // One undo step for each command: the point comes back, then the move, then the removal.
        assert!(state.undo(), "undo removal");
        assert_eq!(points(&state), vec![(40.0, 80.0)]);
        assert!(state.undo(), "undo move");
        assert_eq!(points(&state), vec![(10.0, 20.0)]);
        assert!(state.undo(), "undo add");
        assert!(points(&state).is_empty());

        // A sheet that does not exist adds nothing and does not fail.
        state
            .panel_layout_edit(PanelEdit::AddPoint {
                index: 999,
                key: key.clone(),
                x: 1.0,
                y: 1.0,
            })
            .expect("no such sheet");
        assert!(points(&state).is_empty());
    }

    #[test]
    fn paste_adds_a_copy_in_one_undo_step() {
        let mut state = open_pump();
        let before = current(&state);
        let original = before.panel.devices[0].id.clone();
        let copies = state
            .panel_paste(&[original.clone()], 0, 20.0, 20.0)
            .expect("pasted");
        assert_eq!(copies.len(), 1);
        assert_ne!(copies[0], original);
        assert!(current(&state).panel.device(&copies[0]).is_some());

        assert!(state.undo(), "undo paste");
        assert_eq!(current(&state), before);
    }

    #[test]
    fn logic_copy_and_paste_is_one_undo_step() {
        let mut state = open_pump();
        let before = current(&state);
        let original = before.logic.blocks[0].id.clone();
        let sheet = before
            .layout
            .blocks
            .get(&original)
            .map_or(1, |pos| pos.sheet);
        let text = state
            .logic_copy(std::slice::from_ref(&original))
            .expect("copied");
        let pasted = state
            .logic_paste(&text, sheet, 200.0, 200.0)
            .expect("pasted");
        assert_eq!(pasted.len(), 1);
        assert_ne!(pasted[0], original);
        assert!(current(&state).logic.block(&pasted[0]).is_some());

        assert!(state.undo(), "undo logic paste");
        assert_eq!(current(&state), before);
    }

    #[test]
    fn point_edit_reads_from_json() {
        let edit: PanelEdit = serde_json::from_value(json!({
            "kind": "add_point",
            "index": 0,
            "key": "K1:A2>M1:L1",
            "x": 10,
            "y": 20,
        }))
        .expect("add_point");
        assert_eq!(
            edit,
            PanelEdit::AddPoint {
                index: 0,
                key: "K1:A2>M1:L1".to_owned(),
                x: 10.0,
                y: 20.0,
            }
        );
        let old: Result<PanelEdit, _> =
            serde_json::from_value(json!({"kind": "bend", "key": "K1:A2>M1:L1", "y": 1}));
        assert!(old.is_err());
    }

    #[test]
    fn bus_and_line_carry_on_are_set_and_taken_back() {
        let mut state = open_pump();
        let bus = |k: Option<usize>, to: Option<usize>| PanelEdit::BusTo { index: 0, k, to };
        state
            .panel_layout_edit(bus(Some(1), Some(3)))
            .expect("bus line set");
        assert_eq!(current(&state).panel_layout.bus_line_to(0, 1), Some(3));
        state
            .panel_layout_edit(bus(Some(1), None))
            .expect("bus line taken back");
        assert_eq!(current(&state).panel_layout.bus_line_to(0, 1), None);

        let line = |to: Option<usize>| PanelEdit::LineTo {
            device: "L2.1".to_owned(),
            to,
        };
        state.panel_layout_edit(line(Some(2))).expect("line set");
        assert_eq!(current(&state).panel_layout.line_to("L2.1"), Some(2));
        state
            .panel_layout_edit(line(None))
            .expect("line taken back");
        assert_eq!(current(&state).panel_layout.line_to("L2.1"), None);
    }

    #[test]
    fn label_turn_and_size_are_set_and_undone_per_change() {
        let mut state = open_pump();
        let key = "text:1";
        let style = |turn: u8, size: f32| PanelEdit::LabelStyle {
            key: key.to_owned(),
            turn,
            size,
        };
        state
            .panel_layout_edit(style(1, 20.0))
            .expect("label turned and sized");
        assert_eq!(current(&state).panel_layout.label_style(key), (1, 20.0));
        state
            .panel_layout_edit(style(0, 0.0))
            .expect("label back to its drawn look");
        assert_eq!(current(&state).panel_layout.label_style(key), (0, 0.0));

        // Each change is one undo step.
        assert!(state.undo());
        assert_eq!(current(&state).panel_layout.label_style(key), (1, 20.0));
        assert!(state.undo());
        assert_eq!(current(&state).panel_layout.label_style(key), (0, 0.0));
    }

    #[test]
    fn tree_lists_pins_and_sheets() {
        let state = open_pump();
        let tree = state.tree().expect("tree");
        assert!(!tree.inputs.is_empty(), "pump has input blocks");
        assert!(!tree.outputs.is_empty(), "pump has output blocks");
        assert!(!tree.sheets.is_empty(), "pump has sheets");
        assert!(tree.sheets.iter().all(|s| !s.title.is_empty()));
        assert!(
            !tree.board_name.is_empty() && !tree.board_name.contains(':'),
            "{}",
            tree.board_name
        );
        assert!(
            tree.project_blocks.is_empty(),
            "pump brings no blocks of its own"
        );
        let low = tree.inputs.iter().find(|p| p.id == "sensor").unwrap();
        assert!(low.wired && low.pin == "GPIO34", "{}", low.pin);
    }

    #[test]
    fn a_tag_without_a_pin_is_not_wired() {
        let mut state = open_pump();
        state
            .run(
                "set_params",
                &json!({"id": "sensor", "params": {"pin": -1}}),
            )
            .expect("free the pin");
        let tree = state.tree().expect("tree");
        let low = tree.inputs.iter().find(|p| p.id == "sensor").unwrap();
        assert!(!low.wired && low.pin == NOT_WIRED, "{}", low.pin);
    }

    #[test]
    fn the_shared_i2c_bus_is_set_and_cleared_from_the_tree() {
        let mut state = open_pump();
        assert!(
            !state.tree().expect("tree").i2c.set,
            "the board default until set"
        );
        // The pump's pin (GPIO26) is taken; the input-only GPIO34 cannot carry the bus.
        let pins = state.tree().expect("tree").i2c.pins;
        assert!(pins.iter().any(|p| p.gpio == 26 && !p.free), "{pins:?}");
        assert!(pins.iter().all(|p| p.gpio != 34));
        state
            .bus_edit(&crate::buses::BusEdit::I2cSet { sda: 21, scl: 22 })
            .expect("set");
        let i2c = state.tree().expect("tree").i2c;
        assert_eq!((i2c.set, i2c.sda, i2c.scl), (true, 21, 22));
        assert!(state
            .bus_edit(&crate::buses::BusEdit::I2cSet { sda: 21, scl: 21 })
            .is_err());
        state
            .bus_edit(&crate::buses::BusEdit::I2cClear)
            .expect("clear");
        assert!(!state.tree().expect("tree").i2c.set);
    }

    #[test]
    fn arrays_and_structs_are_made_changed_placed_and_undone() {
        let mut state = open_pump();
        let before = current(&state);
        let edit = |json: Value| serde_json::from_value::<DataEdit>(json).expect("edit");
        state
            .data_edit(&edit(json!({"action": "set_array", "old": null,
                "array": {"name": "temps", "type": "float", "len": 4, "items": [1.5, 2.0]}})))
            .expect("add array");
        state
            .data_edit(&edit(json!({"action": "set_array", "old": "temps",
                "array": {"name": "levels", "type": "int", "len": 8}})))
            .expect("change array");
        state
            .data_edit(&edit(json!({"action": "set_struct", "old": null,
                "structure": {"name": "recipe", "field": [{"name": "temp", "type": "float"}]}})))
            .expect("add struct");
        let id = state
            .data_edit(&edit(
                json!({"action": "add_struct_block", "kind": "struct_unpack",
                "name": "recipe", "sheet": 1, "x": 0.0, "y": 0.0}),
            ))
            .expect("add block")
            .expect("block id");
        let tree = state.tree().expect("tree");
        assert_eq!(tree.arrays[0].array.name, "levels");
        assert!(!tree.arrays[0].used);
        assert!(tree.structs[0].placed, "{id} stands on sheet 1");
        assert!(state
            .data_edit(&edit(json!({"action": "remove_array", "name": "missing"})))
            .is_err());
        for _ in 0..4 {
            assert!(state.undo());
        }
        assert_eq!(current(&state), before);
    }

    #[test]
    fn sparkplug_blocks_are_added_and_kept_below_mqtt() {
        use crate::network::ServiceEdit;
        let mut state = open_pump();
        let toggle = |kind: &str, on| ServiceEdit::Toggle {
            kind: kind.to_owned(),
            on,
        };
        let add = |kind: &str| ServiceEdit::AddSparkplug {
            kind: kind.to_owned(),
        };
        assert!(state.service_edit(&add("sparkplug_node")).is_err());
        state.service_edit(&toggle("wifi", true)).unwrap();
        state.service_edit(&toggle("mqtt", true)).unwrap();
        assert!(state.service_edit(&add("mqtt_publish")).is_err());
        state.service_edit(&add("sparkplug_node")).unwrap();
        assert!(state.service_edit(&add("sparkplug_node")).is_err());
        state.service_edit(&add("sparkplug_metric")).unwrap();
        state.service_edit(&add("sparkplug_metric")).unwrap();

        let rows = state.tree().unwrap().network.sparkplug;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].kind, "sparkplug_node");
        assert_eq!(rows[1].kind, "sparkplug_metric");
        assert_eq!(rows[2].kind, "sparkplug_metric");
        assert!(rows.iter().all(|b| !b.placed));

        let metric = &rows[1].id;
        state
            .run(
                "place_on_sheet",
                &serde_json::json!({
                    "id": metric, "sheet": 1, "x": 1200.0, "y": 1200.0
                }),
            )
            .unwrap();
        assert!(state.tree().unwrap().network.sparkplug[1].placed);
        state.service_edit(&toggle("mqtt", false)).unwrap();
        assert!(state.tree().unwrap().network.sparkplug.is_empty());
        state.service_edit(&toggle("mqtt", true)).unwrap();
        let after = state.tree().unwrap().network.sparkplug;
        assert!(after[1].placed);
        assert_eq!(after[1].id, *metric);
        assert_eq!(after.len(), 3);
    }

    #[test]
    fn sparkplug_command_is_explicit_and_placeable_from_mqtt_tree() {
        use crate::network::ServiceEdit;
        let mut state = open_pump();
        let command = || ServiceEdit::AddSparkplug {
            kind: "sparkplug_command".to_owned(),
        };
        assert!(state.service_edit(&command()).is_err());
        for kind in ["wifi", "mqtt"] {
            state
                .service_edit(&ServiceEdit::Toggle {
                    kind: kind.to_owned(),
                    on: true,
                })
                .unwrap();
        }
        assert!(state.tree().unwrap().network.sparkplug.is_empty());
        state.service_edit(&command()).unwrap();
        let item = &state.tree().unwrap().network.sparkplug[0];
        assert_eq!(item.kind, "sparkplug_command");
        assert_eq!(item.caption, "Command");
        assert!(!item.placed);
        state
            .run(
                "place_on_sheet",
                &serde_json::json!({
                    "id": item.id, "sheet": 1, "x": 600.0, "y": 800.0,
                }),
            )
            .unwrap();
        assert!(state.tree().unwrap().network.sparkplug[0].placed);
    }

    #[test]
    fn network_services_turn_on_off_and_hold_topics() {
        use crate::network::ServiceEdit;
        let mut state = open_pump();
        let before = current(&state);
        let toggle = |kind: &str, on: bool| ServiceEdit::Toggle {
            kind: kind.to_owned(),
            on,
        };
        let net = state.tree().expect("tree").network;
        assert_eq!(net.services.len(), 2, "web and MQTT come with a network");
        assert!(net.services.iter().all(|s| !s.on && s.id.is_none()));

        state.service_edit(&toggle("wifi", true)).expect("wifi on");
        state.service_edit(&toggle("mqtt", true)).expect("mqtt on");
        state
            .service_edit(&ServiceEdit::AddTopic {
                kind: "mqtt_publish".to_owned(),
            })
            .expect("topic");
        state.service_edit(&toggle("web_ui", true)).expect("web on");
        state
            .service_edit(&toggle("web_ui", false))
            .expect("web off");
        let net = state.tree().expect("tree").network;
        let service = |kind: &str| net.services.iter().find(|s| s.kind == kind).expect(kind);
        assert!(service("wifi").on && !service("wifi").placed);
        assert!(
            service("web_ui").id.is_some() && !service("web_ui").on,
            "the page stays, switched off"
        );
        assert_eq!(net.topics.len(), 1);
        assert_eq!(net.pages.len(), 1, "the web interface has its first page");
        assert!(state.service_edit(&toggle("pump", true)).is_err());
        for _ in 0..5 {
            assert!(state.undo());
        }
        assert_eq!(current(&state), before);
    }

    #[test]
    fn mqtt_switch_keeps_settings_topics_links_and_local_password() {
        use crate::network::ServiceEdit;
        let mut state = open_pump();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/mqtt_wasm");
        state
            .open_project_obj(Project::load(path).unwrap())
            .unwrap();
        let original = current(&state);
        assert!(original.mqtt_enabled());
        let id = original
            .logic
            .blocks
            .iter()
            .find(|b| b.kind == "mqtt")
            .unwrap()
            .id
            .clone();
        state
            .run(
                "set_params",
                &json!({"id": id, "params": {
                    "broker": "example.invalid", "port": 1884, "user": "test-user",
                    "client_id": "test-client", "password": "test-secret"
                }}),
            )
            .unwrap();
        let configured = current(&state);
        state
            .service_edit(&ServiceEdit::Toggle {
                kind: "mqtt".into(),
                on: false,
            })
            .unwrap();
        let mut disabled = current(&state);
        assert!(!disabled.mqtt_enabled());
        assert_eq!(disabled.logic, configured.logic);
        assert_eq!(disabled.layout, configured.layout);
        let tree = state.tree().unwrap().network;
        let mqtt = tree.services.iter().find(|s| s.kind == "mqtt").unwrap();
        assert!(!mqtt.on);
        assert_eq!(mqtt.id.as_deref(), Some(id.as_str()));
        assert!(tree.topics.is_empty() && tree.sparkplug.is_empty());
        let lib = state.library_data().clone();
        let mut local = crab_core::LocalValues::default();
        disabled.take_local(&lib, &mut local);
        assert_eq!(
            local.get("mqtt", "password", "example.invalid"),
            Some("test-secret")
        );
        let saved = disabled.archive_bytes(&[]).unwrap();
        let reopened = Project::from_archive_bytes(&saved, &disabled.path).unwrap();
        assert_eq!(reopened.config.run.mqtt_enabled, Some(false));
        assert!(!reopened
            .logic
            .block(&id)
            .unwrap()
            .params
            .contains_key("password"));
        state.open_project_obj(reopened).unwrap();
        state
            .service_edit(&ServiceEdit::Toggle {
                kind: "mqtt".into(),
                on: true,
            })
            .unwrap();
        let restored = current(&state).with_local(&lib, &local);
        assert!(restored.mqtt_enabled());
        assert_eq!(restored.logic, configured.with_local(&lib, &local).logic);
        assert_eq!(restored.layout, configured.layout);
        assert_eq!(state.tree().unwrap().network.topics.len(), 2);
    }

    #[test]
    fn modbus_switch_keeps_roles_and_round_trips() {
        use crate::buses::BusEdit;
        let mut state = open_pump();
        assert!(!state.tree().expect("tree").network.modbus_enabled);
        state
            .bus_edit(&BusEdit::Add {
                kind: "modbus_rtu_master".into(),
            })
            .expect("master");
        assert!(state.tree().expect("tree").network.modbus_enabled);
        let master = state.tree().expect("tree").modbus[0].blocks[0]
            .row
            .id
            .clone();
        state
            .bus_edit(&BusEdit::AddDevice { master })
            .expect("device");
        let device = state.tree().expect("tree").modbus[0].blocks[0]
            .devices
            .as_ref()
            .unwrap()[0]
            .id
            .clone();
        state
            .bus_edit(&BusEdit::AddTag { owner: device })
            .expect("tag");
        let modbus = state.tree().expect("tree").modbus;
        for on in [false, true] {
            state
                .service_edit(&crate::network::ServiceEdit::Toggle {
                    kind: "modbus".into(),
                    on,
                })
                .expect("toggle Modbus");
            let tree = state.tree().expect("tree");
            assert_eq!(tree.network.modbus_enabled, on);
            assert_eq!(tree.modbus, modbus);
            let serialized =
                toml::to_string(&current(&state).config).expect("save project settings");
            let restored: crab_core::project::ProjectConfig =
                toml::from_str(&serialized).expect("load project settings");
            assert_eq!(restored.run.modbus_enabled, Some(on));
        }
    }

    #[test]
    fn zigbee_move_preserves_block_and_reuses_free_endpoint() {
        use crate::{buses::BusEdit, network::ServiceEdit};
        let mut state = open_pump();
        let mut p = current(&state);
        p.config.board.fqbn = "esp32:esp32:esp32c6".into();
        p.config.board.model = None;
        state.open_project_obj(p).unwrap();
        state
            .service_edit(&ServiceEdit::Toggle {
                kind: "zigbee".into(),
                on: true,
            })
            .unwrap();
        for _ in 0..2 {
            state
                .bus_edit(&BusEdit::ZigbeeDeviceAdd {
                    kind: "temp".into(),
                    name: String::new(),
                })
                .unwrap();
        }
        let add = |n| BusEdit::ZigbeeEndpointAdd {
            device_id: format!("zb_dev_{n}"),
        };
        for n in [1, 1, 1, 2] {
            state.bus_edit(&add(n)).unwrap();
        }
        let p = current(&state);
        let (words, ids) = p.zigbee_inventory().unwrap();
        // Each temperature device occupies one four-bit slot (kind 3).
        let kinds = 0x33;
        assert_eq!(words, [kinds, 65543, 0]);
        let id = ids.iter().find(|(_, v)| **v == 2).unwrap().0.to_string();
        state
            .bus_edit(&BusEdit::ZigbeeEndpointMove {
                block_id: id.clone(),
                device_id: "zb_dev_2".into(),
            })
            .unwrap();
        let p = current(&state);
        let (words, ids) = p.zigbee_inventory().unwrap();
        assert_eq!(words, [kinds, 196613, 0]);
        assert_eq!(ids[id.as_str()], 18);
        state.bus_edit(&add(1)).unwrap();
        assert_eq!(
            current(&state).zigbee_inventory().unwrap().0,
            [kinds, 196615, 0]
        );
    }
    #[test]
    fn zigbee_only_appears_on_c6_and_keeps_dependent_blocks_when_switched_off() {
        use crate::{buses::BusEdit, network::ServiceEdit};
        let mut state = open_pump();
        let toggle = |on| ServiceEdit::Toggle {
            kind: "zigbee".into(),
            on,
        };
        let add = |kind: &str| BusEdit::Add { kind: kind.into() };
        for chip in ["esp32", "esp32s3", "esp32c3"] {
            let mut p = current(&state);
            p.config.board.fqbn = format!("esp32:esp32:{chip}");
            p.config.board.model = None;
            state.open_project_obj(p).unwrap();
            assert!(state.tree().unwrap().network.zigbee.is_none());
            assert!(state.service_edit(&toggle(true)).is_err());
        }
        let mut p = current(&state);
        p.config.board.fqbn = "esp32:esp32:esp32c6".into();
        state.open_project_obj(p).unwrap();
        assert!(!state.tree().unwrap().network.zigbee.unwrap().enabled);
        assert!(state.bus_edit(&add("zigbee_join")).is_err());
        assert!(state.bus_edit(&add("zigbee_on_off")).is_err());
        state.service_edit(&toggle(true)).unwrap();
        let network = state.tree().unwrap().network.zigbee.unwrap();
        assert_eq!(network.join.len(), 1);
        assert!(
            !network.join[0].placed,
            "managed connection starts in the tree"
        );
        assert!(state.bus_edit(&add("zigbee_join")).is_err());
        state.bus_edit(&add("zigbee_on_off")).unwrap();
        for _ in 0..6 {
            state.bus_edit(&add("zigbee_sensor_probe")).unwrap();
        }
        assert!(state.bus_edit(&add("zigbee_sensor_probe")).is_err());
        let sensors = state.tree().unwrap().network.zigbee.unwrap().sensors;
        assert_eq!(sensors.len(), 6);
        assert!(sensors.iter().all(|b| !b.placed));
        let p = current(&state);
        let slots: Vec<_> = p
            .logic
            .blocks
            .iter()
            .filter(|b| b.kind == "zigbee_sensor_probe")
            .map(crate::buses::sensor_profile_slot)
            .collect();
        assert_eq!(slots, [(0, 1), (1, 1), (2, 1), (0, 2), (1, 2), (2, 2)]);
        let nodes = state.tree().unwrap().network.zigbee.unwrap();
        assert_eq!(nodes.join.len(), 1);
        assert_eq!(nodes.on_off.len(), 1);
        assert!(state
            .bus_edit(&BusEdit::Remove {
                id: nodes.join[0].id.clone()
            })
            .is_err());
        state.service_edit(&toggle(false)).unwrap();
        let hidden = state.tree().unwrap().network.zigbee.unwrap();
        assert!(!hidden.enabled);
        assert_eq!((&hidden.join, &hidden.on_off), (&nodes.join, &nodes.on_off));
        assert!(state
            .library_view()
            .builtin
            .iter()
            .flat_map(|g| g.items.iter())
            .all(|item| !item.kind.starts_with("zigbee_")));
        let saved = toml::to_string(&current(&state).config).unwrap();
        let restored: crab_core::project::ProjectConfig = toml::from_str(&saved).unwrap();
        assert_eq!(restored.run.zigbee_enabled, Some(false));
        state.service_edit(&toggle(true)).unwrap();
        assert_eq!(state.tree().unwrap().network.zigbee.unwrap(), nodes);
    }

    #[test]
    fn uart_read_dialog_offers_one_reader_per_free_port() {
        use crate::buses::BusEdit;
        let mut state = open_pump();
        let read = |port| BusEdit::UartReadAdd { port };
        assert_eq!(state.tree().unwrap().uart.read_ports, [-1]);
        assert!(state.bus_edit(&read(1)).is_err());
        for number in [1, 2] {
            state
                .bus_edit(&BusEdit::UartToggle { number, on: true })
                .unwrap();
        }
        assert_eq!(state.tree().unwrap().uart.read_ports, [1, 2, -1]);
        for (port, remaining) in [(1, vec![2, -1]), (2, vec![-1]), (-1, vec![])] {
            state.bus_edit(&read(port)).unwrap();
            assert!(state.bus_edit(&read(port)).is_err());
            let tree = state.tree().unwrap().uart;
            assert_eq!(tree.read_ports, remaining);
            assert_eq!(tree.can_add_read, !remaining.is_empty());
        }
        assert_eq!(state.tree().unwrap().uart.reads.len(), 3);
    }

    #[test]
    fn uart_control_is_placed_and_moved_from_its_enabled_port() {
        use crate::buses::BusEdit;
        let mut state = open_pump();
        assert!(state
            .library_view()
            .builtin
            .iter()
            .flat_map(|g| g.items.iter())
            .all(|i| i.kind != "uart_control"));
        let place = |x| BusEdit::UartPlace {
            number: 2,
            sheet: 1,
            x,
            y: 120,
        };
        assert!(state.bus_edit(&place(220)).is_err());
        state
            .bus_edit(&BusEdit::UartToggle {
                number: 2,
                on: true,
            })
            .expect("enable UART2");
        assert!(state
            .tree()
            .unwrap()
            .uart
            .ports
            .iter()
            .any(|u| u.number == 2 && u.pullable));
        state
            .bus_edit(&place(220))
            .expect("place UART2 control from the tree");
        let p = current(&state);
        let control = p
            .logic
            .blocks
            .iter()
            .find(|b| b.kind == "uart_control")
            .unwrap();
        assert_eq!(
            control.params.get("port"),
            Some(&crab_core::ParamValue::Int(2))
        );
        let id = control.id.clone();
        assert_eq!(p.layout.blocks[&id].x, 220);
        state
            .bus_edit(&place(310))
            .expect("move the same UART2 control");
        let p = current(&state);
        assert_eq!(
            p.logic
                .blocks
                .iter()
                .filter(|b| b.kind == "uart_control")
                .count(),
            1
        );
        assert_eq!(p.layout.blocks[&id].x, 310);
        assert!(state.undo());
        assert_eq!(current(&state).layout.blocks[&id].x, 220);
    }

    #[test]
    fn uart_migration_preserves_settings_and_refuses_to_break_connections() {
        use crate::buses::{self, BusEdit};
        use crab_core::uart::UartConfig;
        use crab_core::{Block, Link, ParamValue, PortRef};
        let state = open_pump();
        let mut project = current(&state);
        let mut legacy = Block {
            id: "legacy_uart".into(),
            kind: "uart_config".into(),
            ..Block::default()
        };
        legacy.params.insert("speed".into(), ParamValue::Int(19200));
        legacy
            .params
            .insert("format".into(), ParamValue::Text("".into()));
        project.logic.blocks.push(legacy.clone());
        let mut duplicate = legacy;
        duplicate.id = "legacy_dup".into();
        duplicate
            .params
            .insert("format".into(), ParamValue::Text("8N1".into()));
        project.logic.blocks.push(duplicate);
        let config = UartConfig {
            speed: 19200,
            ..UartConfig::new(2)
        };
        let tree = || buses::uart_tree(&project, &state.library);
        assert_eq!(
            tree()
                .ports
                .into_iter()
                .find(|port| port.number == 2)
                .unwrap()
                .config,
            Some(config.clone())
        );

        let edit = BusEdit::UartMigrate {
            config: config.clone(),
        };
        project.logic.links.push(Link {
            from: PortRef::new("legacy_uart", "baud"),
            to: PortRef::new("some_block", "in"),
        });
        let linked = project.clone();
        assert!(buses::apply(&mut project, &state.library, &edit).is_err());
        assert_eq!(project.logic, linked.logic);
        assert_eq!(project.config.uart, linked.config.uart);
        project.logic.links.pop();

        buses::apply(&mut project, &state.library, &edit).expect("migrate duplicate static blocks");
        assert!(project.logic.block("legacy_uart").is_none());
        assert!(project.logic.block("legacy_dup").is_none());
        let port = buses::uart_tree(&project, &state.library)
            .ports
            .into_iter()
            .find(|p| p.number == 2)
            .unwrap();
        assert_eq!(port.config, Some(config));
        assert!(port.block.is_none());
    }

    #[test]
    fn uart_modbus_and_radio_are_built_from_the_tree() {
        use crate::buses::BusEdit;
        let mut state = open_pump();
        let before = current(&state);
        let add = |kind: &str| BusEdit::Add {
            kind: kind.to_owned(),
        };
        state
            .bus_edit(&BusEdit::UartToggle {
                number: 2,
                on: true,
            })
            .expect("uart on");
        let mut config = state
            .tree()
            .expect("tree")
            .uart
            .ports
            .iter()
            .find(|u| u.number == 2)
            .and_then(|u| u.config.clone())
            .expect("config");
        config.speed = 19200;
        state
            .bus_edit(&BusEdit::UartSet { config })
            .expect("uart set");
        state.bus_edit(&add("uart_send")).expect("send");
        state.bus_edit(&add("modbus_rtu_master")).expect("master");
        let master = state.tree().expect("tree").modbus[0].blocks[0]
            .row
            .id
            .clone();
        state
            .bus_edit(&BusEdit::AddDevice {
                master: master.clone(),
            })
            .expect("device");
        let device = state.tree().expect("tree").modbus[0].blocks[0]
            .devices
            .as_ref()
            .expect("devices")[0]
            .id
            .clone();
        state
            .bus_edit(&BusEdit::AddTag {
                owner: device.clone(),
            })
            .expect("tag");
        state.bus_edit(&add("lora_e220")).expect("modem");
        state.bus_edit(&add("oled")).expect("oled");
        let oled = state.tree().expect("tree").displays[0].displays[0]
            .row
            .id
            .clone();
        state
            .bus_edit(&BusEdit::DisplayMenu {
                display: oled.clone(),
                on: true,
            })
            .expect("menu");
        assert!(state.tree().expect("tree").displays[0].displays[0].menu);
        state
            .bus_edit(&BusEdit::Remove { id: oled })
            .expect("remove display");
        assert!(
            current(&state)
                .logic
                .blocks
                .iter()
                .all(|b| b.kind != "menu"),
            "the menu goes with it"
        );
        assert!(state.bus_edit(&add("pump")).is_err());

        let tree = state.tree().expect("tree");
        let uart2 = tree
            .uart
            .ports
            .iter()
            .find(|u| u.number == 2)
            .expect("uart2");
        assert_eq!(uart2.config.as_ref().map(|c| c.speed), Some(19200));
        assert_eq!(tree.uart.sends.len(), 1);
        let device_item = &tree.modbus[0].blocks[0].devices.as_ref().expect("devices")[0];
        assert!(
            device_item.caption.contains("Unit 1"),
            "{}",
            device_item.caption
        );
        assert_eq!(device_item.tags.len(), 1);
        assert!(
            device_item.tags[0]
                .row
                .caption
                .starts_with("reg_0 · Holding int 0"),
            "{}",
            device_item.tags[0].row.caption
        );
        assert!(!tree.radio[0].can_add, "one modem per board");

        // The master goes with its device and the device's tag.
        state
            .bus_edit(&BusEdit::Remove { id: master })
            .expect("remove");
        let tree = state.tree().expect("tree");
        assert!(tree.modbus[0].blocks.is_empty());
        assert!(current(&state).logic.block(&device).is_none());

        // Eleven edits: the refused one is not a step.
        for _ in 0..11 {
            assert!(state.undo());
        }
        assert_eq!(current(&state), before);
    }

    #[test]
    fn tree_lists_expanders_with_taken_pins() {
        let mut state = open_pump();
        state
            .run("set_expander", &json!({"id": "relays", "chip": "pcf8575"}))
            .expect("set_expander");
        let tree = state.tree().expect("tree");
        let e = &tree.expanders[0];
        assert_eq!(
            (e.id.as_str(), e.chip.as_str(), e.chip_name.as_str()),
            ("relays", "pcf8575", "PCF8575")
        );
        assert_eq!((e.taken, e.pins, e.sda), (0, 16, -1));
    }

    #[test]
    fn pins_say_placed_and_main_port_type() {
        let mut state = open_pump();
        let tree = state.tree().expect("tree");
        let types = ["bool", "int", "float", "string", "any"];
        for item in tree.inputs.iter().chain(&tree.outputs) {
            assert!(types.contains(&item.ty.as_str()), "{item:?}");
        }
        // Every pump pin stands on a sheet in the example.
        assert!(tree.inputs.iter().chain(&tree.outputs).all(|p| p.placed));
        // Taking a tag off the sheet clears `placed` (pump has no copies of tags).
        let id = tree.inputs[0].id.clone();
        state
            .run("delete_from_sheet", &json!({"id": id}))
            .expect("delete_from_sheet");
        let tree = state.tree().expect("tree");
        let item = tree
            .inputs
            .iter()
            .find(|p| p.id == id)
            .expect("still in the tree");
        assert!(!item.placed);
    }

    #[test]
    fn variables_say_used_init_and_retain() {
        let mut state = open_pump();
        state
            .run(
                "set_variable",
                &json!({"name": "limit", "type": "float", "init": 22.5, "description": "уставка"}),
            )
            .expect("set_variable");
        // Retain is a project setting of the variable; set it directly.
        state.project.as_mut().expect("open").logic.vars[0].retain = true;
        let tree = state.tree().expect("tree");
        let var = &tree.variables[0];
        assert_eq!(var.name, "limit");
        assert!(!var.used);
        assert_eq!(var.init, json!(22.5));
        assert!(var.retain);

        state
            .run(
                "add_variable_block",
                &json!({"var": "limit", "write": false}),
            )
            .expect("add_variable_block");
        let tree = state.tree().expect("tree");
        assert!(tree.variables[0].used);

        // A variable without an initial value has null.
        state
            .run("set_variable", &json!({"name": "flag", "type": "bool"}))
            .expect("set_variable");
        let tree = state.tree().expect("tree");
        let flag = tree
            .variables
            .iter()
            .find(|v| v.name == "flag")
            .expect("flag");
        assert_eq!(flag.init, Value::Null);
        assert!(!flag.used && !flag.retain);
    }

    #[test]
    fn status_after_open() {
        let state = open_pump();
        let status = state.status();
        assert!(status.path.is_some());
        assert!(!status.dirty);
        assert!(!status.can_undo);
        assert!(!status.can_redo);
    }

    #[test]
    fn no_project_gives_russian_error() {
        let mut state = AppState::new();
        assert_eq!(state.tree().unwrap_err(), NO_PROJECT);
        assert_eq!(state.run("get_schema", &json!({})).unwrap_err(), NO_PROJECT);
        assert!(state.status().path.is_none());
    }

    #[test]
    fn commands_outside_the_project_are_refused() {
        let mut state = open_pump();
        for name in OUTSIDE_PROJECT {
            let err = state.run(name, &json!({})).unwrap_err();
            assert!(err.contains("кнопку"), "{name}: {err}");
            assert!(state.run_batch(&[(name.to_owned(), json!({}))]).is_err());
        }
    }

    #[test]
    fn failed_batch_changes_nothing_and_ok_batch_is_one_undo_step() {
        let mut state = open_pump();
        let before = state.open_project().unwrap().clone();
        let depth = state.undo.len();
        let add = |id: &str| ("add_block".to_owned(), json!({"type": "not", "id": id}));
        let bad = ("add_block".to_owned(), json!({"type": "no_such_block"}));
        assert!(state.run_batch(&[add("zz1"), bad]).is_err());
        assert!(*state.open_project().unwrap() == before);
        assert_eq!(state.undo.len(), depth);
        assert!(!state.dirty);

        state.run_batch(&[add("zz1"), add("zz2")]).unwrap();
        assert_eq!(state.undo.len(), depth + 1);
        assert!(state.undo());
        assert!(*state.open_project().unwrap() == before);
    }

    #[test]
    fn run_read_command() {
        let mut state = open_pump();
        let schema = state.run("get_schema", &json!({})).expect("get_schema");
        assert!(schema.get("logic").is_some());
    }

    #[test]
    fn edit_undo_redo() {
        let mut state = open_pump();
        let before = current(&state);
        let blocks_before = before.logic.blocks.len();

        state
            .run("add_block", &json!({"type": "add", "id": "test_add"}))
            .expect("add_block");
        let after = current(&state);
        assert_eq!(after.logic.blocks.len(), blocks_before + 1);
        assert!(state.status().dirty);
        assert!(state.status().can_undo);

        assert!(state.undo());
        assert_eq!(current(&state), before, "undo restores the project");
        assert!(state.status().can_redo);

        assert!(state.redo());
        assert_eq!(current(&state), after, "redo reapplies the edit");
        assert!(!state.status().can_redo);
    }

    #[test]
    fn failed_edit_changes_nothing() {
        let mut state = open_pump();
        let before = current(&state);
        let result = state.run("add_block", &json!({"type": "no_such_block_type"}));
        assert!(result.is_err());
        assert_eq!(current(&state), before);
        assert!(!state.status().can_undo);
        assert!(!state.status().dirty);
    }

    #[test]
    fn edits_and_undo_are_refused_while_debug_or_sim_holds_the_project() {
        let mut state = open_pump();
        let lock = state.edit_lock();
        let before = current(&state);
        let add = json!({"type": "add", "id": "lock_add"});
        lock.set_debug(true);
        let err = state.run("add_block", &add).expect_err("locked by debug");
        assert_eq!(err, "Правка заблокирована: подключена отладка");
        assert_eq!(current(&state), before);
        assert!(!state.undo(), "undo is refused while debug runs");
        lock.set_debug(false);
        lock.set_sim(true);
        let err = state.run("add_block", &add).expect_err("locked by sim");
        assert_eq!(err, "Правка заблокирована: идёт симуляция");
        lock.set_sim(false);
        state.run("add_block", &add).expect("edit after unlock");
        assert_ne!(current(&state), before);
    }

    #[test]
    fn save_as_then_reopen_equals() {
        let mut state = open_pump();
        let path = temp_file("save-as");
        state.save_as(&path, false).expect("save_as");
        assert!(!state.status().dirty);

        let mut reopened = AppState::new();
        reopened.open(&path).expect("reopen");
        assert_eq!(
            current(&reopened),
            current(&state),
            "reopened project equals the saved one"
        );
        std::fs::remove_dir_all(path.parent().expect("parent")).ok();
    }

    #[test]
    fn save_as_moves_the_current_path_and_refuses_an_existing_file() {
        let mut state = open_pump();
        let first = temp_file("as-first");
        let second = first.with_file_name("second.crab");
        state.save_as(&first, false).expect("save under a new path");
        assert_eq!(state.status().path, Some(first.display().to_string()));

        state
            .save_as(&second, false)
            .expect("save under another new path");
        assert_eq!(state.status().path, Some(second.display().to_string()));

        let err = state
            .save_as(&first, false)
            .expect_err("existing file refused");
        assert!(err.starts_with(ALREADY_EXISTS), "{err}");
        assert_eq!(
            state.status().path,
            Some(second.display().to_string()),
            "path kept after refusal"
        );

        state.save_as(&first, true).expect("overwrite when asked");
        assert_eq!(state.status().path, Some(first.display().to_string()));
        std::fs::remove_dir_all(first.parent().expect("parent")).ok();
    }

    #[test]
    fn save_is_refused_after_the_file_changed_on_disk() {
        let mut state = open_pump();
        let path = temp_file("changed");
        state.save_as(&path, false).expect("save_as");
        state.save().expect("save after own save");
        state.save().expect("second own save");

        let mut other = AppState::new();
        other.open(&path).expect("other opens");
        other.save_with(true).expect("other writes");
        std::fs::write(&path, b"changed by another program").expect("external write");

        let err = state.save().expect_err("refused");
        assert!(err.starts_with(CHANGED_ON_DISK), "{err}");
        state.save_with(true).expect("forced save");
        state.save().expect("own save after forced one");
        std::fs::remove_dir_all(path.parent().expect("parent")).ok();
    }

    /// Where the wire is let go on the sheet of the pump's power side (index 1): a supply line
    /// at `y` 74, the terminal `M1:L` (a motor, no switching pole) and the terminal `Q2:1` (a
    /// supply pole of a breaker).
    const BUS_POINT: (f32, f32) = (250.0, 74.0);
    const Q2_SUPPLY: (f32, f32) = (430.0, 154.0);
    const EMPTY_PAPER: (f32, f32) = (5.0, 5.0);

    #[test]
    fn a_wire_let_go_on_a_supply_line_joins_the_line() {
        let mut state = open_pump();
        let line =
            crab_schematic::nets::mains(state.open_project().expect("project").panel.supply)[0];
        state
            .panel_connect(1, "M1:L", BUS_POINT.0, BUS_POINT.1, 1.0)
            .expect("connect to the line");
        let project = current(&state);
        let link = WireLink {
            from: "M1:L".to_owned(),
            to: format!("bus:{line}"),
        };
        assert!(
            project.panel.links.contains(&link),
            "{:?}",
            project.panel.links
        );
        // One undo step takes the wire back.
        assert!(state.undo());
        assert!(!current(&state).panel.links.contains(&link));
    }

    #[test]
    fn a_supply_pole_let_go_on_a_supply_line_feeds_its_device() {
        let mut state = open_pump();
        state
            .panel_connect(1, "Q1:1", BUS_POINT.0, BUS_POINT.1, 1.0)
            .expect("the breaker is fed from the line");
        assert!(state.undo());
    }

    #[test]
    fn a_wire_let_go_on_a_terminal_joins_it_and_its_own_start_is_refused() {
        let mut state = open_pump();
        state
            .panel_connect(1, "M1:L", Q2_SUPPLY.0, Q2_SUPPLY.1, 1.0)
            .expect("connect to the terminal");
        let link = WireLink {
            from: "M1:L".to_owned(),
            to: "Q2:1".to_owned(),
        };
        assert!(current(&state).panel.links.contains(&link));
        // Released on its own terminal: nothing ends there, no edit.
        let before = state.status().can_undo;
        assert!(state.panel_connect(1, "M1:L", 255.0, 574.0, 1.0).is_err());
        assert_eq!(state.status().can_undo, before);
    }

    #[test]
    fn a_wire_let_go_on_empty_paper_is_refused_without_an_edit() {
        let mut state = open_pump();
        let before = state.status().can_undo;
        let project = current(&state);
        let error = state
            .panel_connect(1, "M1:L", EMPTY_PAPER.0, EMPTY_PAPER.1, 1.0)
            .expect_err("empty paper");
        assert!(error.contains("Провод не попал"), "{error}");
        assert_eq!(state.status().can_undo, before);
        assert_eq!(current(&state).panel.links, project.panel.links);
    }

    #[test]
    fn manual_wire_connection_keeps_device_in_its_placed_position() {
        let mut state = open_pump();
        let dir = state.open_project().expect("project").path.clone();
        let _ = dir;
        // Set up a main incoming switch feeding Q2.2..Q2.5 plus a free Q2.6 at (895, 250).
        let panel_toml = r#"
supply = "ac400"

[[device]]
id = "Q2.1"
kind = "switch"
poles = 3
main = true
load = "Q2.2"

[[device]]
id = "Q2.2"
kind = "breaker"
poles = 3

[[device]]
id = "Q2.3"
kind = "breaker"
poles = 3
from = "Q2.1"

[[device]]
id = "Q2.4"
kind = "breaker"
poles = 3
from = "Q2.1"

[[device]]
id = "Q2.5"
kind = "breaker"
poles = 3
from = "Q2.1"

[[device]]
id = "Q2.6"
kind = "breaker"
poles = 1
free = true
"#;
        state
            .edit_project(|project| {
                project.panel = toml::from_str(panel_toml).expect("panel");
                project.panel_layout = Default::default();
                project.panel_layout.format = "a4".to_owned();
                project
                    .panel_layout
                    .place("Q2.6", crab_core::SheetId::Power(0), 895.0, 250.0);
                Ok(())
            })
            .expect("setup");

        let positions_of = |s: &AppState| -> Vec<(String, [f32; 2])> {
            let sheet = s.panel_sheet(1).expect("power sheet");
            ["Q2.1", "Q2.2", "Q2.3", "Q2.4", "Q2.5", "Q2.6"]
                .iter()
                .map(|id| {
                    let item = sheet
                        .items
                        .iter()
                        .find(|i| i.device.as_deref() == Some(*id))
                        .unwrap_or_else(|| panic!("missing {id}"));
                    ((*id).to_owned(), [item.bbox[0], item.bbox[1]])
                })
                .collect()
        };

        let before = positions_of(&state);
        let l3_point = {
            let sheet = state.panel_sheet(1).expect("power sheet");
            let bus = sheet
                .items
                .iter()
                .find(|i| i.kind == "bus" && i.key.as_deref() == Some("bus:0:2"))
                .expect("L3 bus");
            (bus.bbox[0] + bus.bbox[2] / 2.0, bus.bbox[1])
        };
        state
            .panel_connect(1, "Q2.6:1", l3_point.0, l3_point.1, 1.0)
            .expect("connect Q2.6 to L3 bus");
        let project = current(&state);
        let q26 = project.panel.device("Q2.6").expect("device");
        assert!(!q26.free);
        assert_eq!(q26.conductors, vec!["L3".to_owned()]);
        let after = positions_of(&state);
        for ((id, b), (_, a)) in before.iter().zip(&after) {
            assert!(
                (a[0] - b[0]).abs() <= 5.0 && (a[1] - b[1]).abs() <= 5.0,
                "{id} jumped from {b:?} to {a:?}"
            );
        }
    }
}
