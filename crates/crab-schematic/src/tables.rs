//! The tables of the documentation: the terminals of the board, the wires and the bill of
//! materials. Each is a [`Table`]: it is drawn on sheets (as many as the rows need) and written
//! as CSV for a spreadsheet.

use crab_core::{DeviceKind, Project};

use crate::canvas::{Align, Canvas, CHAR_W, INK, TEXT as FONT, TEXT_L, THICK, THIN, WEAK};
use crate::doc::{Page, Sheet};
use crate::lang::Lang;
use crate::nets::{end_name, Nets, WireClass};

const ROW_H: f32 = 20.0;
const HEAD_H: f32 = 30.0;
/// Room above the table for its caption.
const CAPTION_ROOM: f32 = 50.0;
/// Room below the last row for the total.
const FOOTER_ROOM: f32 = 40.0;

/// A table: the head, the rows and the total line.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Caption of the table and of its sheets.
    pub title: String,
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Relative widths of the columns.
    pub widths: Vec<f32>,
    /// A line under the table (the total); drawn on the last sheet, not part of the CSV.
    pub footer: Option<String>,
}

/// The three tables of a panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Tables {
    pub terminals: Table,
    pub wires: Table,
    pub bom: Table,
}

/// Name of a kind of device in the bill of materials and in the editor.
pub fn device_kind_name(kind: DeviceKind, lang: Lang) -> &'static str {
    match kind {
        DeviceKind::Feed => lang.pick("Ввод питания", "Supply feed"),
        DeviceKind::Breaker => lang.pick("Автоматический выключатель", "Circuit breaker"),
        DeviceKind::Rcd => lang.pick("УЗО", "Residual-current device"),
        DeviceKind::Fuse => lang.pick("Предохранитель", "Fuse"),
        DeviceKind::Switch => lang.pick("Рубильник", "Disconnector"),
        DeviceKind::Earth => lang.pick("Заземление", "Earth"),
        DeviceKind::Psu => lang.pick("Блок питания", "Power supply"),
        DeviceKind::Contactor => lang.pick("Контактор", "Contactor"),
        DeviceKind::Relay => lang.pick("Реле", "Relay"),
        DeviceKind::Motor => lang.pick("Двигатель", "Motor"),
        DeviceKind::Load => lang.pick("Нагрузка", "Load"),
        DeviceKind::Terminal => lang.pick("Клеммник", "Terminal block"),
        DeviceKind::Sensor => lang.pick("Датчик", "Sensor"),
        DeviceKind::Button => lang.pick("Кнопка", "Push button"),
        DeviceKind::Aux => lang.pick("Дополнительный контакт", "Auxiliary contact"),
        DeviceKind::Line => lang.pick("Линия питания", "Supply line"),
        DeviceKind::Module => lang.pick("Модуль", "Module"),
    }
}

fn class_name(class: WireClass, lang: Lang) -> &'static str {
    match class {
        WireClass::Power => lang.pick("Силовой", "Power"),
        WireClass::Control => lang.pick("Управление 24 В", "Control 24 V"),
        WireClass::Protective => lang.pick("Защитный PE", "Protective earth"),
        WireClass::Signal => lang.pick("Сигнал", "Signal"),
    }
}

/// The three tables of the panel of `project`.
pub fn build_tables(project: &Project, nets: &Nets, lang: Lang) -> Tables {
    Tables {
        terminals: terminals_table(project, nets, lang),
        wires: wires_table(nets, lang),
        bom: bom_table(project, lang),
    }
}

/// Terminals of the board: the terminal, the input or output of the project, the device and the
/// wire.
pub fn terminals_table(project: &Project, nets: &Nets, lang: Lang) -> Table {
    let rows = nets
        .board_terminals
        .iter()
        .map(|t| {
            let device = project.panel.device(&t.device);
            let direction = match device.map(|d| d.kind) {
                Some(DeviceKind::Contactor | DeviceKind::Relay) => lang.pick("выход", "output"),
                _ => lang.pick("вход", "input"),
            };
            vec![
                format!("{}:{}", crate::nets::BOARD, t.terminal),
                t.tag.clone(),
                direction.to_owned(),
                device.map_or_else(|| t.device.clone(), |d| d.designation()),
                t.wire.to_string(),
            ]
        })
        .collect::<Vec<_>>();
    Table {
        title: lang
            .pick("Перечень клемм контроллера", "Controller terminals")
            .to_owned(),
        head: [
            lang.pick("Клемма", "Terminal"),
            lang.pick("Вход или выход проекта", "Project input or output"),
            lang.pick("Направление", "Direction"),
            lang.pick("Устройство", "Device"),
            lang.pick("Провод №", "Wire no."),
        ]
        .map(str::to_owned)
        .to_vec(),
        widths: vec![2.0, 3.0, 2.0, 2.0, 1.5],
        footer: Some(format!(
            "{} {}",
            lang.pick("Клемм:", "Terminals:"),
            rows.len()
        )),
        rows,
    }
}

/// All the wires, by number.
pub fn wires_table(nets: &Nets, lang: Lang) -> Table {
    // A wire that is not numbered (`0`) is not listed.
    let mut wires: Vec<_> = nets.wires.iter().filter(|w| w.number > 0).collect();
    wires.sort_by_key(|w| w.number);
    let rows = wires
        .iter()
        .map(|w| {
            vec![
                w.number.to_string(),
                class_name(w.class, lang).to_owned(),
                end_name(&w.from),
                end_name(&w.to),
            ]
        })
        .collect::<Vec<_>>();
    Table {
        title: lang.pick("Перечень проводов", "Wire list").to_owned(),
        head: [
            lang.pick("Провод №", "Wire no."),
            lang.pick("Тип", "Type"),
            lang.pick("Откуда", "From"),
            lang.pick("Куда", "To"),
        ]
        .map(str::to_owned)
        .to_vec(),
        widths: vec![1.5, 3.0, 3.0, 3.0],
        footer: Some(format!(
            "{} {}",
            lang.pick("Проводов:", "Wires:"),
            rows.len()
        )),
        rows,
    }
}

/// The bill of materials: devices of one kind, rating and part number are one line.
pub fn bom_table(project: &Project, lang: Lang) -> Table {
    struct Line<'a> {
        kind: DeviceKind,
        rating: &'a str,
        part: &'a str,
        /// The element and the data of a module: modules of different elements or data are
        /// different lines.
        element: &'a str,
        data: &'a std::collections::BTreeMap<String, String>,
        designations: Vec<String>,
    }
    let mut lines: Vec<Line> = Vec::new();
    for d in &project.panel.devices {
        match lines.iter_mut().find(|l| {
            l.kind == d.kind
                && l.rating == d.rating
                && l.part == d.part
                && l.element == d.element
                && l.data == &d.data
        }) {
            Some(line) => line.designations.push(d.designation()),
            None => lines.push(Line {
                kind: d.kind,
                rating: &d.rating,
                part: &d.part,
                element: &d.element,
                data: &d.data,
                designations: vec![d.designation()],
            }),
        }
    }
    // A module is named by its element; its data fields follow the rating.
    let name_of = |l: &Line| match project.panel.element(l.element) {
        Some(e) if l.kind == DeviceKind::Module => e.name.clone(),
        _ => device_kind_name(l.kind, lang).to_owned(),
    };
    let rating_of = |l: &Line| {
        let fields = l.data.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| {
            let caption = project
                .panel
                .element(l.element)
                .and_then(|e| e.fields.iter().find(|f| f.name == *k))
                .map_or(k.as_str(), |f| {
                    if f.caption.is_empty() {
                        f.name.as_str()
                    } else {
                        f.caption.as_str()
                    }
                });
            format!("{caption}: {v}")
        });
        std::iter::once(l.rating.to_owned())
            .filter(|r| !r.is_empty())
            .chain(fields)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let total: usize = lines.iter().map(|l| l.designations.len()).sum();
    let rows = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            vec![
                (i + 1).to_string(),
                l.designations.join(", "),
                name_of(l),
                rating_of(l),
                l.part.to_owned(),
                l.designations.len().to_string(),
            ]
        })
        .collect();
    Table {
        title: lang.pick("Спецификация", "Bill of materials").to_owned(),
        head: [
            lang.pick("Поз.", "Item"),
            lang.pick("Обозначение", "Designation"),
            lang.pick("Наименование", "Name"),
            lang.pick("Параметры", "Rating"),
            lang.pick("Артикул", "Part number"),
            lang.pick("Кол.", "Qty"),
        ]
        .map(str::to_owned)
        .to_vec(),
        widths: vec![1.0, 4.0, 4.0, 3.0, 3.0, 1.0],
        footer: Some(format!(
            "{} {total}",
            lang.pick("Итого изделий:", "Total devices:")
        )),
        rows,
    }
}

/// Breaks `text` into lines of at most `room` characters (at a space or a comma when there is one).
fn wrap(text: &str, room: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest: Vec<char> = text.chars().collect();
    while rest.len() > room {
        let at = rest[..room]
            .iter()
            .rposition(|c| *c == ' ' || *c == ',')
            .filter(|&i| i > 0)
            .map_or(room, |i| i + 1);
        lines.push(rest.drain(..at).collect::<String>().trim().to_owned());
    }
    lines.push(rest.into_iter().collect::<String>().trim().to_owned());
    lines
}

/// The lines of a cell and their font size: the text is wrapped onto two lines, the size shrinks
/// (to half at most) before anything is cut; only a cell that still does not fit ends in `..`.
fn fit(text: &str, width: f32) -> (Vec<String>, f32) {
    let mut size = FONT;
    loop {
        let room = ((width - 10.0) / (CHAR_W / FONT * size)).max(1.0) as usize;
        let lines = wrap(text, room);
        if lines.len() <= 2 {
            return (lines, size);
        }
        if size <= FONT * 0.5 {
            let mut lines = lines;
            lines.truncate(2);
            let last = lines.pop().unwrap_or_default();
            let cut: String = last.chars().take(room.saturating_sub(2)).collect();
            lines.push(format!("{cut}.."));
            return (lines, size);
        }
        size = (size * 0.9).max(FONT * 0.5);
    }
}

/// Rows of one sheet.
fn rows_per_sheet(page: &Page) -> usize {
    ((page.y1() - page.y0() - CAPTION_ROOM - HEAD_H - FOOTER_ROOM) / ROW_H) as usize
}

/// The sheets of a table: the head is repeated on each, the total is on the last one. An empty
/// table has no sheets.
pub fn table_sheets(table: &Table, page: &Page) -> Vec<Sheet> {
    let top = page.y0() + CAPTION_ROOM;
    if table.rows.is_empty() {
        return Vec::new();
    }
    let per = rows_per_sheet(page);
    let pages: Vec<&[Vec<String>]> = table.rows.chunks(per).collect();
    let total_pages = pages.len();
    let sum: f32 = table.widths.iter().sum();
    let width = page.x1() - page.x0();
    let xs: Vec<f32> = table
        .widths
        .iter()
        .scan(page.x0(), |x, w| {
            let at = *x;
            *x += width * w / sum;
            Some(at)
        })
        .collect();
    let col_w = |i: usize| width * table.widths[i] / sum;

    let mut sheets = Vec::new();
    for (index, rows) in pages.iter().enumerate() {
        let mut c = Canvas::new();
        c.bold(
            page.x0() + 2.0,
            page.y0() + 20.0,
            &table.title,
            TEXT_L,
            Align::Left,
            INK,
        );
        let bottom = top + HEAD_H + rows.len() as f32 * ROW_H;
        // The head.
        c.line(&[(page.x0(), top), (page.x1(), top)], THICK, INK);
        for (i, head) in table.head.iter().enumerate() {
            c.bold(
                xs[i] + 5.0,
                top + HEAD_H / 2.0,
                head,
                FONT,
                Align::Left,
                INK,
            );
        }
        c.line(
            &[(page.x0(), top + HEAD_H), (page.x1(), top + HEAD_H)],
            THICK,
            INK,
        );
        // The rows.
        for (r, row) in rows.iter().enumerate() {
            let y = top + HEAD_H + r as f32 * ROW_H;
            for (i, cell) in row.iter().enumerate() {
                let (lines, size) = fit(cell, col_w(i));
                let step = size * 1.1;
                let top_line = y + ROW_H / 2.0 - step * (lines.len() - 1) as f32 / 2.0;
                for (n, line) in lines.iter().enumerate() {
                    let at = top_line + n as f32 * step;
                    c.text(xs[i] + 5.0, at, line, size, Align::Left, INK);
                }
            }
            c.line(
                &[(page.x0(), y + ROW_H), (page.x1(), y + ROW_H)],
                THIN,
                WEAK,
            );
        }
        // The columns.
        for &x in xs.iter().chain(std::iter::once(&page.x1())) {
            c.line(&[(x, top), (x, bottom)], THIN, INK);
        }
        c.line(&[(page.x0(), bottom), (page.x1(), bottom)], THICK, INK);
        if index + 1 == total_pages {
            if let Some(footer) = &table.footer {
                c.bold(
                    page.x0() + 2.0,
                    bottom + 22.0,
                    footer,
                    FONT,
                    Align::Left,
                    INK,
                );
            }
        }
        sheets.push(Sheet::new(
            None,
            if total_pages > 1 {
                format!("{} ({}/{total_pages})", table.title, index + 1)
            } else {
                table.title.clone()
            },
            c,
        ));
    }
    sheets
}

/// The table as CSV: `;` between the cells (a spreadsheet in a Russian locale opens it as is),
/// UTF-8 with a byte order mark, a cell that starts like a formula (`=`, `+`, `-`, `@`) gets a `'` in front, a cell with `;`, `"` or a line break in quotes.
pub fn to_csv(table: &Table) -> String {
    fn cell(text: &str) -> String {
        // A cell a spreadsheet would run as a formula is made a text.
        let safe;
        let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            safe = format!("'{text}");
            safe.as_str()
        } else {
            text
        };
        if text.contains([';', '"', '\n', '\r']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text.to_owned()
        }
    }
    let mut out = String::from('\u{feff}');
    for row in std::iter::once(&table.head).chain(&table.rows) {
        let line: Vec<String> = row.iter().map(|c| cell(c)).collect();
        out.push_str(&line.join(";"));
        out.push_str("\r\n");
    }
    out
}
