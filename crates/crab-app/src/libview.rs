//! The block library of the right panel, as in the egui editor (`crab-editor/src/panels.rs`,
//! `userlib.rs`): built-in groups without the blocks that come from the tag tree and the services,
//! plus the arrays and structures; the user tree of packs, folders and blocks of `user_library/`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crab_core::library::is_valid_folder_name;
use crab_core::pack::PackInfo;
use crab_core::Library;
use serde::Serialize;

/// Groups whose blocks are added from the project tree on the left, not from the library.
const IO_GROUP: &str = "Входы и выходы";
const WEB_GROUP: &str = "Веб-интерфейс";
const DISPLAY_GROUP: &str = "Дисплеи";
const RADIO_GROUP: &str = "Радио";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibraryView {
    /// Built-in groups, ordered semantically as in egui.
    pub builtin: Vec<LibGroup>,
    pub user: UserTree,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibGroup {
    pub group: String,
    pub items: Vec<LibItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    /// Short symbol of the block (`TON`), when it differs from the name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UserTree {
    /// Folders of `user_library/` as paths `Набор/Папка`, parents before children.
    pub folders: Vec<UserFolder>,
    /// Blocks with their folder (`group`, `""` — the root), sorted by name.
    pub blocks: Vec<UserBlock>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UserFolder {
    pub path: String,
    /// Version of a pack (a top folder with `pack.toml`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UserBlock {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub description: String,
    pub group: String,
}

/// The library for the panel; `model` is the board of the open project (blocks of other boards
/// are not offered).
pub fn view(lib: &Library, model: Option<&str>, user_dir: &Path) -> LibraryView {
    let mut groups: BTreeMap<String, Vec<LibItem>> = BTreeMap::new();
    for b in lib.iter() {
        let info = &b.def.info;
        let kind = info.kind.as_str();
        if lib.is_user(kind)
            || [IO_GROUP, WEB_GROUP, DISPLAY_GROUP, RADIO_GROUP].contains(&info.group.as_str())
            || crab_core::project::MODBUS_KINDS.contains(&kind)
            || crab_core::project::UART_KINDS.contains(&kind)
            || crab_core::project::is_screen_kind(kind)
            || info.hidden
            || !info.fits_board(model)
        {
            continue;
        }
        let symbol = info
            .symbol
            .clone()
            .filter(|s| !s.is_empty() && *s != info.name);
        groups.entry(info.group.clone()).or_default().push(LibItem {
            kind: info.kind.clone(),
            name: info.name.clone(),
            symbol,
            description: info.description.clone(),
        });
    }
    // Widgets of the web page and of the screens: one block each, the kind is chosen in the block.
    for (kind, name, description) in [
        (
            "widget_web",
            crab_core::widget_blocks::WEB_BLOCK_NAME,
            "Виджет веб-страницы, уже созданный в конструкторе: выбирается в блоке, по его виду у блока появляются вход или выход.",
        ),
        (
            "widget_screen",
            crab_core::widget_blocks::SCREEN_BLOCK_NAME,
            "Виджет экрана, уже созданный в конструкторе: выбирается в блоке, по его виду у блока появляются вход или выход.",
        ),
    ] {
        groups.entry("Виджеты".to_owned()).or_default().push(LibItem {
            kind: kind.to_owned(),
            name: name.to_owned(),
            symbol: None,
            description: description.to_owned(),
        });
    }
    // The array and structure blocks are built in, not files of the library: groups of their own.
    for op in crab_core::array_blocks::ArrayOp::ALL {
        let (name, description) = op.caption();
        groups
            .entry("Массивы".to_owned())
            .or_default()
            .push(LibItem {
                kind: op.kind().to_owned(),
                name: name.to_owned(),
                symbol: None,
                description: description.to_owned(),
            });
    }
    for kind in [
        crab_core::struct_blocks::PACK,
        crab_core::struct_blocks::UNPACK,
    ] {
        let (name, description) = crab_core::struct_blocks::caption(kind);
        groups
            .entry("Структуры".to_owned())
            .or_default()
            .push(LibItem {
                kind: kind.to_owned(),
                name: name.to_owned(),
                symbol: None,
                description: description.to_owned(),
            });
    }
    let mut builtin: Vec<LibGroup> = groups
        .into_iter()
        .map(|(group, items)| LibGroup { group, items })
        .collect();
    builtin.sort_by(|a, b| {
        crab_core::library::builtin_group_key(&a.group)
            .cmp(&crab_core::library::builtin_group_key(&b.group))
    });

    let mut folders: Vec<UserFolder> = lib
        .user_folders()
        .map(|path| UserFolder {
            path: path.to_owned(),
            version: (!path.contains('/'))
                .then(|| PackInfo::read(&user_dir.join(path)).ok())
                .flatten()
                .map(|p| p.version),
        })
        .collect();
    folders.sort_by(|a, b| a.path.cmp(&b.path));
    let mut blocks: Vec<UserBlock> = lib
        .iter()
        .filter(|b| lib.is_user(&b.def.info.kind) && !lib.is_project(&b.def.info.kind))
        .map(|b| UserBlock {
            kind: b.def.info.kind.clone(),
            name: b.def.info.name.clone(),
            description: b.def.info.description.clone(),
            group: b.def.info.group.clone(),
        })
        .collect();
    blocks.sort_by(|a, b| a.name.cmp(&b.name));
    LibraryView {
        builtin,
        user: UserTree { folders, blocks },
    }
}

/// A folder of `user_library/` by its path; `""` is the library itself. Only paths made of valid
/// folder names inside the library are accepted.
fn folder_path(user_dir: &Path, path: &str) -> Result<PathBuf, String> {
    if path.is_empty() {
        return Ok(user_dir.to_path_buf());
    }
    if !path.split('/').all(is_valid_folder_name) {
        return Err(format!("недопустимый путь папки «{path}»"));
    }
    Ok(user_dir.join(path))
}

fn check_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if !is_valid_folder_name(name) {
        return Err("Нельзя использовать символы < > : \" / \\ | ? * и пустое имя".to_owned());
    }
    Ok(name)
}

/// A new folder `name` inside `parent` (a pack or a folder; `""` — a new section at the top).
pub fn create_folder(user_dir: &Path, parent: &str, name: &str) -> Result<(), String> {
    let name = check_name(name)?;
    let new = folder_path(user_dir, parent)?.join(name);
    if new.exists() {
        return Err(format!("«{name}» здесь уже есть"));
    }
    fs::create_dir_all(&new).map_err(|e| format!("Папка не создана: {e}"))
}

/// Renames the folder `path` to `name`, keeping its place.
pub fn rename_folder(user_dir: &Path, path: &str, name: &str) -> Result<(), String> {
    let name = check_name(name)?;
    if path.is_empty() {
        return Err("нужна папка".to_owned());
    }
    let old = folder_path(user_dir, path)?;
    let new = old.with_file_name(name);
    if new == old {
        return Ok(());
    }
    if new.exists() {
        return Err(format!("«{name}» здесь уже есть"));
    }
    fs::rename(&old, &new).map_err(|e| format!("Папка не переименована: {e}"))
}

/// Deletes the folder `path` when it is empty, as in egui.
pub fn delete_folder(user_dir: &Path, path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("нужна папка".to_owned());
    }
    let dir = folder_path(user_dir, path)?;
    let empty = fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none());
    if !empty {
        return Err(format!(
            "«{}» не пуста: сначала удалите или перенесите блоки и папки из неё",
            path.rsplit('/').next().unwrap_or(path)
        ));
    }
    fs::remove_dir(&dir).map_err(|e| format!("Папка не удалена: {e}"))
}

/// Deletes a user block: its folder inside `user_library/`, never anything outside it.
pub fn delete_block(lib: &Library, user_dir: &Path, kind: &str) -> Result<(), String> {
    let block = lib.get(kind).ok_or_else(|| format!("нет блока «{kind}»"))?;
    if !lib.is_user(kind) {
        return Err("Встроенный блок удалить нельзя".to_owned());
    }
    if !block.dir.starts_with(user_dir) || block.dir == user_dir {
        return Err("Блок не удалён: он не в папке пользовательских блоков".to_owned());
    }
    fs::remove_dir_all(&block.dir).map_err(|e| format!("Блок не удалён: {e}"))
}

/// Moves a user block into another folder (`""` — the root).
pub fn move_block(lib: &Library, user_dir: &Path, kind: &str, folder: &str) -> Result<(), String> {
    let block = lib
        .get(kind)
        .filter(|_| lib.is_user(kind))
        .ok_or_else(|| format!("нет пользовательского блока «{kind}»"))?;
    let target = folder_path(user_dir, folder)?;
    let dest = target.join(kind);
    if dest.exists() {
        return Err(format!("Блок не перенесён: {} уже есть", dest.display()));
    }
    fs::create_dir_all(&target)
        .and_then(|()| fs::rename(&block.dir, &dest))
        .map_err(|e| format!("Блок не перенесён: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Library {
        let mut state = crate::state::AppState::new();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump");
        state.open(&path).expect("examples/pump opens");
        state.library_data().clone()
    }

    #[test]
    fn builtin_groups_follow_egui() {
        let v = view(&lib(), None, Path::new("no-user-dir"));
        let names: Vec<&str> = v.builtin.iter().map(|g| g.group.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|g| crab_core::library::builtin_group_key(g));
        assert_eq!(names, sorted, "groups ordered semantically");
        assert_eq!(names.first().copied(), Some("Базовые элементы"));
        let pos = |name: &str| names.iter().position(|&g| g == name).unwrap();
        assert!(pos("Таймеры") < pos("Сеть"));
        assert!(pos("Сеть") < pos("Прочее"));
        assert!(
            !names.contains(&IO_GROUP),
            "inputs and outputs come from the tag tree"
        );
        assert!(names.contains(&"Массивы") && names.contains(&"Структуры"));
        let timer = v
            .builtin
            .iter()
            .flat_map(|g| &g.items)
            .find(|i| i.kind == "timer_on")
            .expect("the on-delay timer is offered");
        assert_eq!(timer.symbol.as_deref(), Some("TON"));
    }

    #[test]
    fn folders_are_made_renamed_and_removed_inside_the_library() {
        let dir = std::env::temp_dir().join(format!("crab-libview-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        create_folder(&dir, "", "Набор").expect("section");
        create_folder(&dir, "Набор", "Папка").expect("folder");
        assert!(create_folder(&dir, "Набор", "Папка").is_err(), "no twins");
        assert!(
            create_folder(&dir, "../x", "y").is_err(),
            "no way out of the library"
        );
        assert!(delete_folder(&dir, "Набор").is_err(), "not empty");
        rename_folder(&dir, "Набор/Папка", "Другая").expect("rename");
        assert!(dir.join("Набор/Другая").is_dir());
        delete_folder(&dir, "Набор/Другая").expect("empty folder");
        delete_folder(&dir, "Набор").expect("empty section");
        let _ = fs::remove_dir_all(&dir);
    }
}
