//! Elements of the panel made by the user (`specs/panel-elements`): a module with groups of
//! terminals (supply, inputs of sensors, a communication bus, outputs). One element is a file
//! `library/panel/<id>/element.toml`; the copy of an element in use lives in the project.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ident::is_valid_ident;
use crate::toml_io::{parse_toml, read_toml, to_toml};
use crate::{Error, Result};

/// Name of the file of an element in its folder.
pub const ELEMENT_FILE: &str = "element.toml";

/// The side of the box a group of terminals stands on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    #[default]
    Top,
    Bottom,
}

/// What the terminals of a group are for. The checks of the panel read it: the terminals of a
/// `bus` are joined only to the terminals of the same name of another module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupKind {
    /// Anything else.
    #[default]
    Plain,
    /// The supply of the module.
    Power,
    /// A communication bus (`A`, `B`, `GND` of RS-485).
    Bus,
    /// Inputs of sensors.
    Inputs,
    /// Outputs: the contacts of the module, drawn and listed like the contacts of a relay.
    Outputs,
}

/// A group of terminals with a caption, standing on one side of the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalGroup {
    /// Caption written by the terminals of the group (`Питание`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    #[serde(default)]
    pub kind: GroupKind,
    #[serde(default)]
    pub side: Side,
    /// Names (numbers) of the terminals in the order they stand.
    pub terminals: Vec<String>,
}

impl TerminalGroup {
    /// A group of `count` terminals numbered from `first`: `1`, `2`, `3`…
    pub fn numbered(
        caption: &str,
        kind: GroupKind,
        side: Side,
        first: usize,
        count: usize,
    ) -> Self {
        Self {
            caption: caption.to_owned(),
            kind,
            side,
            terminals: (first..first + count).map(|n| n.to_string()).collect(),
        }
    }
}

/// The size of the box in cells and the cell every terminal stands in along its side (spec
/// panel-elements, task 10). Empty (`cols = 0`): the terminals stand one after another.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    /// For every group, the cell of each of its terminals along the side of the group.
    #[serde(default)]
    pub cells: Vec<Vec<u16>>,
    /// Where the drawing (SVG) stands in the box; `None`: it fills the room the captions leave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg_at: Option<SvgAt>,
    /// The frame of the box is not drawn: the drawing is the element, the terminals stay on the
    /// border of the grid.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frameless: bool,
}

/// The rectangle of the drawing in the box, in cells from its top left corner, and its turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SvgAt {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Turn of the drawing in degrees, clockwise.
    #[serde(default)]
    pub angle: f32,
}

impl SvgAt {
    /// The rectangle in the middle of a box of `cols` x `rows` cells, a cell off its border.
    pub fn centered(cols: u16, rows: u16) -> Self {
        Self {
            x: 1.0,
            y: 1.0,
            w: f32::from(cols.saturating_sub(2).max(1)),
            h: f32::from(rows.saturating_sub(2).max(1)),
            angle: 0.0,
        }
    }
}

impl Grid {
    pub fn is_empty(&self) -> bool {
        self.cols == 0
    }
}

/// A field of data of a device made from the element (article, maker, power…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementField {
    pub name: String,
    /// Caption in the properties; the name when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
}

/// The definition of an element: what the palette and the sheets know about it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementDef {
    /// Id of the element, the name of its folder (`thermo2`).
    pub id: String,
    /// Name in the palette.
    pub name: String,
    /// Letters of the designation of a device (`A` gives `-A1`).
    pub prefix: String,
    /// Group of the palette the element stands in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<ElementField>,
    #[serde(default, rename = "terminal_group")]
    pub groups: Vec<TerminalGroup>,
    /// The drawing inside the box: the text of an SVG file (spec panel-elements, task 8). It is
    /// kept in the element, so the element is one file and the copy in the project carries it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub svg: String,
    /// Size of the box and places of the terminals on its border (empty: the old layout).
    #[serde(default, skip_serializing_if = "Grid::is_empty")]
    pub grid: Grid,
    /// Whether a module of this element can connect to the power supply and how many phases it takes
    /// (`1`, `2`, or `3`). `None` means manual wiring only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_phases: Option<u8>,
}

impl ElementDef {
    /// All terminals with the index of their group, in the order of the groups.
    pub fn terminals(&self) -> impl Iterator<Item = (usize, &str)> {
        self.groups
            .iter()
            .enumerate()
            .flat_map(|(g, group)| group.terminals.iter().map(move |t| (g, t.as_str())))
    }

    /// Checks the definition; the message tells what is wrong.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !is_valid_ident(&self.id) {
            return Err(format!("id элемента «{}» не годится", self.id));
        }
        if self.name.trim().is_empty() {
            return Err("у элемента нет названия".into());
        }
        if self.prefix.is_empty() || !self.prefix.chars().all(|c| c.is_ascii_uppercase()) {
            return Err(format!(
                "префикс обозначения «{}»: нужны заглавные латинские буквы",
                self.prefix
            ));
        }
        if self.groups.is_empty() {
            return Err("у элемента нет ни одного вывода".into());
        }
        let mut seen: Vec<&str> = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            if group.terminals.is_empty() {
                return Err(format!("группа {} без выводов", g + 1));
            }
            for name in &group.terminals {
                // Links are written `device:terminal`, and wires `a:1>b:2`.
                if name.is_empty() || name.contains([':', '>', '/', ' ']) {
                    return Err(format!("имя вывода «{name}» не годится"));
                }
                if seen.contains(&name.as_str()) {
                    return Err(format!("вывод «{name}» назван дважды"));
                }
                seen.push(name);
            }
        }
        if let Some(p) = self.power_phases {
            if !(1..=3).contains(&p) {
                return Err("количество фаз питания: от 1 до 3".into());
            }
        }
        self.check_grid()?;
        let mut fields: Vec<&str> = Vec::new();
        for field in &self.fields {
            if field.name.trim().is_empty() || fields.contains(&field.name.as_str()) {
                return Err(format!("поле данных «{}» не годится", field.name));
            }
            fields.push(&field.name);
        }
        Ok(())
    }

    /// Checks the places of the terminals on the grid: each has a cell on the border, and no two
    /// stand in one cell of a side.
    fn check_grid(&self) -> std::result::Result<(), String> {
        let grid = &self.grid;
        if grid.is_empty() {
            return Ok(());
        }
        if grid.rows == 0 || grid.cells.len() != self.groups.len() {
            return Err("расстановка выводов не сходится с группами".into());
        }
        if let Some(at) = &grid.svg_at {
            let sane = [at.x, at.y, at.w, at.h, at.angle]
                .iter()
                .all(|v| v.is_finite())
                && at.w > 0.0
                && at.h > 0.0;
            if !sane {
                return Err("место рисунка не годится".into());
            }
        }
        let mut taken: Vec<(Side, u16)> = Vec::new();
        for (group, cells) in self.groups.iter().zip(&grid.cells) {
            if cells.len() != group.terminals.len() {
                return Err("расстановка выводов не сходится с группами".into());
            }
            for &cell in cells {
                let len = match group.side {
                    Side::Top | Side::Bottom => grid.cols,
                    Side::Left | Side::Right => grid.rows,
                };
                if cell >= len || taken.contains(&(group.side, cell)) {
                    return Err(format!("вывод стоит в клетке {cell}, где нельзя"));
                }
                taken.push((group.side, cell));
            }
        }
        Ok(())
    }

    /// Reads and checks the element from `<dir>/element.toml`.
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(ELEMENT_FILE);
        let def: Self = read_toml(&path)?;
        def.check_in(&path)
    }

    /// Parses and checks the text of an element file; `path` is for the messages.
    pub fn parse(text: &str, path: &Path) -> Result<Self> {
        parse_toml::<Self>(text, path)?.check_in(path)
    }

    fn check_in(self, path: &Path) -> Result<Self> {
        self.validate().map_err(|message| Error::InvalidElement {
            path: path.to_owned(),
            message,
        })?;
        Ok(self)
    }

    /// Writes the element into `<dir>/element.toml`, making the folder.
    pub fn write(&self, dir: &Path) -> Result<()> {
        let path = dir.join(ELEMENT_FILE);
        let text = to_toml(self, &path)?;
        fs::create_dir_all(dir).map_err(|source| Error::Write {
            path: dir.to_owned(),
            source,
        })?;
        fs::write(&path, text).map_err(|source| Error::Write { path, source })
    }
}

/// Folder inside a library root that holds custom panel elements (`library/panel`).
pub const ELEMENTS_DIR: &str = "panel";

/// The folder of the elements of a library root (`library/panel`).
pub fn elements_dir(root: &Path) -> PathBuf {
    root.join(ELEMENTS_DIR)
}

/// Reads every element of `<root>/panel/`. A folder with a broken element is skipped and told in
/// the second list, so one bad file does not hide the others.
pub fn load_elements(root: &Path) -> (Vec<ElementDef>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = fs::read_dir(elements_dir(root)) else {
        return (found, problems);
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join(ELEMENT_FILE).is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        match ElementDef::read(&dir) {
            Ok(def) => found.push(def),
            Err(e) => problems.push(e.to_string()),
        }
    }
    (found, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thermo() -> ElementDef {
        ElementDef {
            id: "thermo2".into(),
            name: "Терморегулятор 2 канала".into(),
            prefix: "A".into(),
            group: "Регуляторы".into(),
            svg: String::new(),
            grid: Default::default(),
            power_phases: None,
            fields: vec![ElementField {
                name: "article".into(),
                caption: "Артикул".into(),
            }],
            groups: vec![
                TerminalGroup {
                    caption: "Питание".into(),
                    kind: GroupKind::Power,
                    side: Side::Top,
                    terminals: vec!["L".into(), "N".into()],
                },
                TerminalGroup::numbered("Датчики", GroupKind::Inputs, Side::Left, 1, 4),
                TerminalGroup {
                    caption: "RS-485".into(),
                    kind: GroupKind::Bus,
                    side: Side::Bottom,
                    terminals: vec!["A".into(), "B".into(), "GND".into()],
                },
                TerminalGroup {
                    caption: "Выходы".into(),
                    kind: GroupKind::Outputs,
                    side: Side::Right,
                    terminals: vec!["13".into(), "14".into(), "23".into(), "24".into()],
                },
            ],
        }
    }

    #[test]
    fn the_element_survives_the_file() {
        let dir = std::env::temp_dir().join(format!("crab-element-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let def = thermo();
        def.validate().unwrap();
        def.write(&dir).unwrap();
        assert_eq!(ElementDef::read(&dir).unwrap(), def);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn terminals_come_in_the_order_of_the_groups() {
        let names: Vec<_> = thermo().terminals().map(|(_, t)| t.to_owned()).collect();
        assert_eq!(
            names,
            ["L", "N", "1", "2", "3", "4", "A", "B", "GND", "13", "14", "23", "24"]
        );
        assert_eq!(thermo().terminals().nth(2).map(|(g, _)| g), Some(1));
    }

    #[test]
    fn numbered_terminals_start_where_asked() {
        let g = TerminalGroup::numbered("", GroupKind::Plain, Side::Top, 5, 3);
        assert_eq!(g.terminals, ["5", "6", "7"]);
    }

    #[test]
    fn a_bad_element_says_what_is_wrong() {
        let mut def = thermo();
        def.groups[1].terminals[0] = "L".into();
        assert!(def.validate().unwrap_err().contains("дважды"));

        let mut def = thermo();
        def.prefix = "а1".into();
        assert!(def.validate().unwrap_err().contains("префикс"));

        let mut def = thermo();
        def.groups[0].terminals[0] = "L 1".into();
        assert!(def.validate().unwrap_err().contains("не годится"));

        let mut def = thermo();
        def.groups.clear();
        assert!(def.validate().unwrap_err().contains("ни одного вывода"));

        let mut def = thermo();
        def.groups[2].terminals.clear();
        assert!(def.validate().unwrap_err().contains("без выводов"));
    }

    #[test]
    fn a_file_written_by_hand_is_read() {
        let text = r#"
id = "mini"
name = "Мини"
prefix = "U"

[[terminal_group]]
caption = "Питание"
kind = "power"
side = "left"
terminals = ["+", "-"]
"#;
        let def = ElementDef::parse(text, Path::new("element.toml")).unwrap();
        assert_eq!(def.groups[0].kind, GroupKind::Power);
        assert_eq!(def.groups[0].side, Side::Left);
        assert!(def.group.is_empty() && def.fields.is_empty());
        // A broken file names its path.
        let err = ElementDef::parse(
            "id = \"x\"\nname = \"X\"\nprefix = \"x\"\n",
            Path::new("a.toml"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("a.toml"), "{err}");
    }

    #[test]
    fn the_library_skips_a_broken_element_and_reports_it() {
        let root = std::env::temp_dir().join(format!("crab-elements-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = elements_dir(&root);
        thermo().write(&dir.join("thermo2")).unwrap();
        fs::create_dir_all(dir.join("broken")).unwrap();
        fs::write(dir.join("broken").join(ELEMENT_FILE), "id = 1").unwrap();
        let (found, problems) = load_elements(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "thermo2");
        assert_eq!(problems.len(), 1);
        fs::remove_dir_all(&root).unwrap();
        // No folder at all is not a problem.
        assert_eq!(load_elements(&root), (Vec::new(), Vec::new()));
    }
}
