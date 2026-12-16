//! User board editor backend (`user_library/boards/<id>/board.toml`).

use std::fs;
use std::path::Path;

use crab_core::boards::{boards_dir, save_board, valid_id, DOCS_FILE};
use crab_core::pins::{Chip, PinFunction};
use crab_core::{BoardDef, Library};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardSummary {
    pub id: String,
    pub name: String,
    pub chip: String,
    pub fqbn: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardRecord {
    pub def: BoardDef,
    pub docs: String,
    pub dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChipPinOption {
    pub gpio: i64,
    pub note: String,
    pub functions: Vec<PinFunction>,
}

/// Lists all user boards in the library.
pub fn list(lib: &Library) -> Vec<BoardSummary> {
    lib.boards()
        .iter()
        .map(|b| BoardSummary {
            id: b.def.info.id.clone(),
            name: b.def.info.name.clone(),
            chip: b.def.info.chip.clone(),
            fqbn: b.def.info.fqbn.clone(),
        })
        .collect()
}

/// Returns the full definition, docs and folder path of user board `id`.
pub fn get(lib: &Library, id: &str) -> Result<BoardRecord, String> {
    let b = lib
        .boards()
        .get(id)
        .ok_or_else(|| format!("плата «{id}» не найдена"))?;
    let docs = fs::read_to_string(b.dir.join(DOCS_FILE)).unwrap_or_default();
    Ok(BoardRecord {
        def: b.def.clone(),
        docs,
        dir: b.dir.display().to_string(),
    })
}

/// Returns usable GPIO pins of `chip` (`esp32`, `esp32c3`, `esp32s3`) with their supported functions.
pub fn chip_pins(chip: &str) -> Result<Vec<ChipPinOption>, String> {
    let chip = match chip {
        "esp32" => Chip::Esp32,
        "esp32c3" => Chip::Esp32C3,
        "esp32s3" => Chip::Esp32S3,
        "esp32c6" => Chip::Esp32C6,
        _ => return Err(format!("неизвестный чип «{chip}»")),
    };
    Ok(chip
        .pins()
        .into_iter()
        .filter(|p| !p.flash)
        .map(|p| {
            let functions = PinFunction::ALL
                .into_iter()
                .filter(|&f| p.chip_can(f))
                .collect();
            let note = p
                .warning
                .clone()
                .or_else(|| p.input_only.then(|| "только вход".to_owned()))
                .or_else(|| p.strapping.then(|| "strapping".to_owned()))
                .unwrap_or_default();
            ChipPinOption {
                gpio: p.gpio,
                note,
                functions,
            }
        })
        .collect())
}

/// Validates and saves `def` and optional `docs.md` into `<user_dir>/boards/<id>/`.
pub fn save(user_dir: &Path, def: &BoardDef, docs: &str) -> Result<String, String> {
    let dir = save_board(user_dir, def).map_err(|e| e.to_string())?;
    let docs_path = dir.join(DOCS_FILE);
    if docs.trim().is_empty() {
        let _ = fs::remove_file(&docs_path);
    } else {
        fs::write(&docs_path, docs).map_err(|e| format!("Не удалось сохранить описание: {e}"))?;
    }
    Ok(dir.display().to_string())
}

/// Deletes user board folder `<user_dir>/boards/<id>/`.
pub fn delete(user_dir: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("недопустимый id платы «{id}»"));
    }
    let dir = boards_dir(user_dir).join(id);
    if !dir.exists() {
        return Err(format!("плата «{id}» не найдена"));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("Не удалось удалить плату: {e}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crab_core::boards::{BoardInfo, BoardPin};

    use super::*;

    #[test]
    fn save_get_and_delete_user_board() {
        let root = std::env::temp_dir().join(format!("crab-boards-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let builtin = root.join("library");
        let user = crab_core::user_library_dir(&builtin);
        fs::create_dir_all(&builtin).unwrap();

        let def = BoardDef {
            info: BoardInfo {
                id: "test_board".to_owned(),
                name: "Тестовая плата".to_owned(),
                chip: "esp32".to_owned(),
                fqbn: "esp32:esp32:esp32".to_owned(),
                version: 1,
                options: BTreeMap::new(),
            },
            pins: vec![BoardPin {
                gpio: 4,
                name: "IN1".to_owned(),
                note: String::new(),
                busy: None,
                functions: Some(vec![PinFunction::Din]),
            }],
            expander_pins: Vec::new(),
            devices: Vec::new(),
        };
        let dir = save(&user, &def, "# Плата\nОписание").expect("saved");
        assert!(dir.ends_with("test_board"));

        let (lib, errors) = Library::load_with_user(&builtin).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(list(&lib).iter().any(|b| b.id == "test_board"));
        let record = get(&lib, "test_board").unwrap();
        assert_eq!(record.def.info.name, "Тестовая плата");
        assert_eq!(record.docs, "# Плата\nОписание");

        let pins = chip_pins("esp32").unwrap();
        assert!(pins.iter().any(|p| p.gpio == 4));

        delete(&user, "test_board").expect("deleted");
        assert!(!boards_dir(&user).join("test_board").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
