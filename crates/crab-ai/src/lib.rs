//! One command set for the AI: the chat in the editor and the MCP server both
//! call [`call`] with tools described by [`tools`], so the logic is written once.
//!
//! A [`Context`] gives the commands access to the project: the MCP server works
//! on the project folder and saves after each edit, the editor works on the open
//! document with undo.

pub mod agent;
pub mod folder;
pub use folder::{pull_project, read_live_values, upload_project, upload_project_with_library};
pub mod openai;
pub mod panel;
pub mod provider;

use std::fs;

use crab_codegen::Program;
use crab_core::expander::taken_pins;
use crab_core::library::{BLOCK_FILE, DOCS_FILE, WASM_FILE};
use crab_core::pins::{pin_uses, BoardLayout};
use crab_core::{
    BlockPos, Expander, ExpanderChip, Library, LibraryBlock, LocalValues, ParamValue, PortRef,
    Project, Severity, Var, VarType,
};
use serde_json::{json, Map, Value};

/// Access to the project for the commands.
pub trait Context {
    fn project(&self) -> &Project;
    fn library(&self) -> &Library;
    /// Folder of user blocks, where new block types are written (`user_library/`).
    fn library_dir(&self) -> std::path::PathBuf;
    /// Applies an edit (one undo step in the editor; saved to disk by the MCP server).
    fn edit(
        &mut self,
        edit: &mut dyn FnMut(&mut Project) -> Result<(), String>,
    ) -> Result<(), String>;
    /// Builds the WASM modules of the sheets and sends them to the board with the master firmware;
    /// returns a short report. `debug`: the modules report every block output.
    fn upload_modules(&mut self, port: Option<String>, debug: bool) -> Result<String, String>;
    /// Latest values from the board: (name, value, forced).
    fn live_values(&mut self) -> Result<Vec<(String, String, bool)>, String>;
    /// Called after a new block type was written to the library.
    fn reload_library(&mut self) -> Result<(), String>;
}

/// A tool as offered to the model: name, description (Russian) and JSON schema.
#[derive(Debug, Clone)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

pub fn tools() -> Vec<Tool> {
    let id = json!({"type": "string", "description": "id блока"});
    let port = json!({"type": "string", "description": "порт в виде «блок.порт»"});
    vec![
        Tool {
            name: "get_schema",
            description: "Прочитать схему проекта: переменные, блоки с параметрами, связи, платы, занятые и свободные выводы (pins) и результат проверки.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "list_block_types",
            description: "Типы блоков библиотеки. Без фильтра — короткий список (тип, название, группа, описание); с фильтром по словам — ещё входы, выходы и параметры найденных блоков.",
            input_schema: json!({"type": "object", "properties": {
                "filter": {"type": "string", "description": "слова для поиска в названии и описании"}
            }}),
        },
        Tool {
            name: "get_block_type",
            description: "Полное описание типа блока, включая документацию docs.md и шаблон кода.",
            input_schema: json!({"type": "object", "properties": {
                "type": {"type": "string"}
            }, "required": ["type"]}),
        },
        Tool {
            name: "add_block",
            description: "Добавить блок. Без id он придумывается сам; без координат блок ставится на свободное место платы.",
            input_schema: json!({"type": "object", "properties": {
                "type": {"type": "string", "description": "тип блока из библиотеки"},
                "id": {"type": "string", "description": "понятный id: буквы (можно русские), цифры, _; без пробелов и точек"},
                "params": {"type": "object", "description": "значения параметров"},
                "sheet": {"type": "integer", "description": "номер платы, по умолчанию 1"},
                "x": {"type": "number"}, "y": {"type": "number"},
                "placed": {"type": "boolean", "description": "false: блок только в дереве, на лист не ставится (по умолчанию true)"}
            }, "required": ["type"]}),
        },
        Tool {
            name: "remove_block",
            description: "Удалить блок вместе с его связями.",
            input_schema: json!({"type": "object", "properties": {"id": id}, "required": ["id"]}),
        },
        Tool {
            name: "batch",
            description: "Выполнить несколько команд одной правкой (одна отмена в редакторе): если одна \
                не прошла, проект не меняется. Возвращает результаты команд по порядку. Без \
                create_block_type, build_panel, upload, read_live_values и вложенного batch.",
            input_schema: json!({"type": "object", "properties": {
                "commands": {"type": "array", "items": {"type": "object", "properties": {
                    "name": {"type": "string", "description": "имя команды"},
                    "args": {"type": "object", "description": "аргументы команды"}
                }, "required": ["name"]}}
            }, "required": ["commands"]}),
        },
        Tool {
            name: "move_block",
            description: "Передвинуть блок на схеме (координаты и плата нужны только редактору).",
            input_schema: json!({"type": "object", "properties": {
                "id": id, "x": {"type": "number"}, "y": {"type": "number"},
                "sheet": {"type": "integer", "description": "номер платы, по умолчанию прежний"}
            }, "required": ["id", "x", "y"]}),
        },
        Tool {
            name: "order_after",
            description: "«Выполнить после»: блок after выполняется после блока before, хотя                 связи между ними нет (например, оба пишут в один тег). Можно между платами.",
            input_schema: json!({"type": "object", "properties": {
                "after": id, "before": id
            }, "required": ["after", "before"]}),
        },
        Tool {
            name: "order_remove",
            description: "Убрать связь «выполнить после» между блоками after и before.",
            input_schema: json!({"type": "object", "properties": {
                "after": id, "before": id
            }, "required": ["after", "before"]}),
        },
        Tool {
            name: "untangle_sheet",
            description: "Разложить блоки платы без наложений: минимальные сдвиги, взаимный порядок                 блоков по x и по y сохраняется. Возвращает число сдвинутых блоков.",
            input_schema: json!({"type": "object", "properties": {
                "sheet": {"type": "integer", "description": "номер платы"}
            }, "required": ["sheet"]}),
        },
        Tool {
            name: "rename_block",
            description: "Переименовать блок; связи обновятся.",
            input_schema: json!({"type": "object", "properties": {
                "id": id, "new_id": {"type": "string"}
            }, "required": ["id", "new_id"]}),
        },
        Tool {
            name: "set_params",
            description: "Задать параметры блока. null возвращает значение по умолчанию. Время — строкой: \"500ms\", \"5s\", \"2m\".",
            input_schema: json!({"type": "object", "properties": {
                "id": id, "params": {"type": "object"}
            }, "required": ["id", "params"]}),
        },
        Tool {
            name: "set_dashboard",
            description: "Сохранить JSON панели CrabDashbord (dashboard.json) или сбросить его (null).",
            input_schema: json!({"type": "object", "properties": {
                "dashboard": {"type": ["object", "null"]}
            }, "required": ["dashboard"]}),
        },
        Tool {
            name: "swap_widget",
            description: "Карточка виджета на листе (создаётся place_on_sheet по id виджета) показывает другой виджет того же семейства (веб или экран): карточка берёт его вид и параметры, связи переходят на одноимённые порты, лишние снимаются. Ответ: новый id карточки и сколько связей снято.",
            input_schema: json!({"type": "object", "properties": {
                "id": id, "with": {"type": "string", "description": "id виджета, созданного в конструкторе"}
            }, "required": ["id", "with"]}),
        },
        Tool {
            name: "connect",
            description: "Соединить выход одного блока со входом другого. Связь в занятый вход заменяет старую.",
            input_schema: json!({"type": "object", "properties": {
                "from": port, "to": port
            }, "required": ["from", "to"]}),
        },
        Tool {
            name: "insert_block_in_link",
            description: "Вставить блок в существующую связь (ту, что ведёт во вход `to`): связь разрывается, концы идут к первому подходящему свободному входу и выходу блока. Укажите либо `block` (блок уже на схеме), либо `type` (новый блок, как в add_block). Блок без выхода получает ответвление от источника (связь остаётся), блок без входа заменяет связь своим выходом; если ничего не подходит, схема не меняется. Ответ: id блока и что сделано (spliced, replaced, branch).",
            input_schema: json!({"type": "object", "properties": {
                "to": port,
                "block": {"type": "string", "description": "id блока, уже стоящего на схеме"},
                "type": {"type": "string", "description": "тип нового блока из библиотеки"}
            }, "required": ["to"]}),
        },
        Tool {
            name: "disconnect",
            description: "Убрать связь, ведущую во вход.",
            input_schema: json!({"type": "object", "properties": {"to": port}, "required": ["to"]}),
        },
        Tool {
            name: "set_wire_bend",
            description: "Сдвинуть вертикальный участок связи, ведущей во вход, на x листа (только вид; null возвращает автоматический путь).",
            input_schema: json!({"type": "object", "properties": {"to": port, "x": {"type": ["number", "null"]}}, "required": ["to"]}),
        },
        Tool {
            name: "set_wire_bend_y",
            description: "Сдвинуть горизонтальный участок связи, ведущей во вход, по y листа (только вид; null возвращает автоматический путь).",
            input_schema: json!({"type": "object", "properties": {"to": port, "y": {"type": ["number", "null"]}}, "required": ["to"]}),
        },
        Tool {
            name: "set_input_const",
            description: "Поставить на вход константу вместо связи (связь во вход убирается) или убрать константу (value = null). Тип значения — как у входа: true/false, целое, число, строка.",
            input_schema: json!({"type": "object", "properties": {
                "input": port,
                "value": {"description": "значение константы; null убирает её"}
            }, "required": ["input", "value"]}),
        },
        Tool {
            name: "bind",
            description: "Привязать порт или параметр блока (текст, целое, число) к переменной проекта без блоков на листе: вход читает переменную, выход пишет в неё, параметр берётся из неё. variable = null снимает привязку. Так настраивают служебные блоки Wi-Fi/Ethernet.",
            input_schema: json!({"type": "object", "properties": {
                "block": {"type": "string", "description": "id блока"},
                "name": {"type": "string", "description": "имя порта или параметра"},
                "variable": {"description": "имя переменной; null снимает привязку"}
            }, "required": ["block", "name", "variable"]}),
        },
        Tool {
            name: "set_param_input",
            description: "Сделать параметр блока (целое, число, время) входом: значение приходит по связи и читается на каждом скане, а число параметра становится значением входа, пока он не подключён. on = false возвращает обычный параметр и убирает связи этого входа. Параметры, которые нужны при генерации кода (размер, шина, вывод), входами не бывают. Вход называется так же, как параметр; время приходит в миллисекундах.",
            input_schema: json!({"type": "object", "properties": {
                "block": {"type": "string", "description": "id блока"},
                "param": {"type": "string", "description": "имя параметра"},
                "on": {"type": "boolean", "description": "false возвращает параметр; по умолчанию true"}
            }, "required": ["block", "param"]}),
        },
        Tool {
            name: "invert_port",
            description: "Инвертировать логический (bool) вход или выход блока (на схеме это кружок инверсии). Инверсию выхода видят все его связи.",
            input_schema: json!({"type": "object", "properties": {
                "port": port,
                "output": {"type": "boolean", "description": "true — выход, false — вход"},
                "on": {"type": "boolean", "description": "false снимает инверсию; по умолчанию true"}
            }, "required": ["port", "output"]}),
        },
        Tool {
            name: "set_variable",
            description: "Создать или изменить переменную (тег). Переменную, которую никто не записывает, можно использовать как уставку.",
            input_schema: json!({"type": "object", "properties": {
                "name": {"type": "string"},
                "type": {"type": "string", "description": "тип переменной: bool, char, byte, short, word, int, unsigned int, long, unsigned long, long long, unsigned long long, int8_t…uint64_t, float, double, String"},
                "init": {"description": "начальное значение"},
                "description": {"type": "string"},
                "retain": {"type": "boolean", "description": "сохранять во флеш (EEPROM): восстанавливается после перезагрузки"},
                "rename_to": {"type": "string"}
            }, "required": ["name", "type"]}),
        },
        Tool {
            name: "remove_variable",
            description: "Удалить переменную вместе с блоками чтения и записи.",
            input_schema: json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
        },
        Tool {
            name: "set_expander",
            description: "Создать или изменить расширитель портов PCF по I²C (PCF8574, PCF8574A, PCF8575). Потом цифровой вход или выход ставят на его вывод командой place_on_expander. Не указанные поля при изменении остаются прежними.",
            input_schema: json!({"type": "object", "properties": {
                "id": {"type": "string", "description": "имя расширителя, например relays"},
                "chip": {"type": "string", "enum": ["pcf8574", "pcf8574a", "pcf8575"], "description": "микросхема: 8, 8 и 16 выводов"},
                "address": {"type": "integer", "description": "адрес I²C: 32–39 (0x20–0x27) у pcf8574 и pcf8575, 56–63 (0x38–0x3F) у pcf8574a; по умолчанию первый"},
                "sda": {"type": "integer", "description": "вывод SDA; вместе с scl, иначе -1 — шина платы по умолчанию"},
                "scl": {"type": "integer"},
                "period": {"type": "string", "description": "период опроса входов, по умолчанию \"20ms\""},
                "rename_to": {"type": "string", "description": "новое имя; блоки на расширителе переедут вместе с ним"}
            }, "required": ["id"]}),
        },
        Tool {
            name: "remove_expander",
            description: "Удалить расширитель. Пока на нём стоят блоки, удаление отклоняется.",
            input_schema: json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}),
        },
        Tool {
            name: "place_on_expander",
            description: "Поставить цифровой вход или выход (digital_in, digital_out) на вывод расширителя вместо GPIO платы. expander = null возвращает блок на GPIO: параметр pin очищается, его надо задать заново (set_params). Занятые выводы смотрите в поле expanders ответа get_schema.",
            input_schema: json!({"type": "object", "properties": {
                "block": {"type": "string", "description": "id блока"},
                "expander": {"description": "имя расширителя; null — снять с расширителя"},
                "pin": {"type": "integer", "description": "номер вывода микросхемы: 0 для P0"}
            }, "required": ["block", "expander"]}),
        },
        Tool {
            name: "add_variable_block",
            description: "Поставить на плату блок чтения (var_get, выход out) или записи (var_set, вход in) переменной. Необязательные x и y задают точку на листе; без них блок ставится в свободное место.",
            input_schema: json!({"type": "object", "properties": {
                "var": {"type": "string"},
                "write": {"type": "boolean"},
                "sheet": {"type": "integer"},
                "x": {"type": "number"},
                "y": {"type": "number"}
            }, "required": ["var", "write"]}),
        },
        Tool {
            name: "set_var_write_enable",
            description: "Включить или выключить вход разрешения записи En у одного блока переменной (var_get или var_set). С En значение пишется в переменную, только пока En = true. Включение превращает блок чтения без связей в запись.",
            input_schema: json!({"type": "object", "properties": {
                "block": {"type": "string", "description": "id блока переменной"},
                "on": {"type": "boolean"}
            }, "required": ["block", "on"]}),
        },
        Tool {
            name: "delete_from_sheet",
            description: "Убрать блок с листа, как Delete в редакторе: сервис (Wi-Fi, MQTT и т. п.) и вход или выход платы (тег) остаются в проекте, их связи и место пропадают; копия тега удаляется; прочие блоки удаляются вместе с связями.",
            input_schema: json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}),
        },
        Tool {
            name: "place_on_sheet",
            description: "Поставить на лист блок проекта (тег, сервис или обычный блок) в точку x, y платы sheet. Тег, который уже стоит на листе, получает копию (id вида «<тег>_2»). Ответ: id поставленного блока.",
            input_schema: json!({"type": "object", "properties": {
                "id": {"type": "string"},
                "sheet": {"type": "integer", "description": "номер платы"},
                "x": {"type": "number"},
                "y": {"type": "number"}
            }, "required": ["id", "sheet", "x", "y"]}),
        },
        Tool {
            name: "remove_tag",
            description: "Убрать тег (вход или выход платы) из проекта вместе со всеми его копиями на листах.",
            input_schema: json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}),
        },
        Tool {
            name: "check",
            description: "Проверить схему: ошибки, предупреждения и порядок выполнения.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "build",
            description: "Собрать модули WASM всех листов схемы (проверка генератора) и вернуть имя и размер каждого. На плату не заливает.",
            input_schema: json!({"type": "object", "properties": {
                "debug": {"type": "boolean", "description": "модули сообщают значения всех выходов (для отладки)"}
            }}),
        },
        Tool {
            name: "upload",
            description: "Собрать модули листов и залить их на плату, на которой уже стоит мастер-прошивка.",
            input_schema: json!({"type": "object", "properties": {
                "port": {"type": "string", "description": "только порт или адрес из настроек платы проекта; обычно не нужен"},
                "debug": {"type": "boolean", "description": "модули сообщают значения всех выходов (для отладки)"}
            }}),
        },
        Tool {
            name: "read_live_values",
            description: "Живые значения выходов блоков и переменных с платы (нужна отладочная прошивка).",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "create_block_type",
            description: "Создать новый пользовательский тип блока (папка user_library/): block.toml, block.wasm и docs.md. Встроенные блоки менять нельзя. Поле group задаёт раздел и папки библиотеки через «/», например «Насосы/Управление». Формат block.toml — как у существующих блоков (см. get_block_type). Логика блока — модуль WASM `block.wasm` (любой язык, интерфейс описан в папке skills рядом с программой), он передаётся в `wasm_base64`; блоки на C++ (шаблон, native.cpp) больше не поддерживаются.",
            input_schema: json!({"type": "object", "properties": {
                "type": {"type": "string"},
                "block_toml": {"type": "string"},
                "wasm_base64": {"type": "string", "description": "содержимое block.wasm в base64"},
                "docs": {"type": "string"}
            }, "required": ["type", "block_toml", "wasm_base64"]}),
        },
    ]
    .into_iter()
    .chain(panel::tools())
    .collect()
}

/// Runs one tool. Errors are user-facing text the model can act on.
pub fn call(ctx: &mut dyn Context, name: &str, args: &Value) -> Result<Value, String> {
    let empty = Map::new();
    let args = args.as_object().unwrap_or(&empty);
    let s = |key: &str| -> Result<String, String> {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("нужен строковый аргумент «{key}»"))
    };
    let port = |key: &str| -> Result<PortRef, String> {
        s(key)?
            .parse()
            .map_err(|e: crab_core::PortRefError| e.to_string())
    };
    if let Some(result) = panel::call(ctx, name, &Value::Object(args.clone())) {
        return result;
    }
    let lib = ctx.library().clone();
    match name {
        "get_schema" => {
            let p = ctx.project();
            Ok(json!({
                "project": p.config.project.name,
                "board": p.config.board.fqbn,
                "logic": p.logic,
                "sheets": p.layout.sheets,
                "placement": p.layout.blocks,
                "view": block_view(p, &lib),
                "pins": pins(p, &lib),
                "expanders": expanders(p, &lib),
                "check": report(p, &lib),
                "dashboard": p.dashboard.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()),
            }))
        }
        "list_block_types" => {
            let filter = args
                .get("filter")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let list: Vec<Value> = lib
                .iter()
                .filter(|b| {
                    let i = &b.def.info;
                    filter.is_empty()
                        || filter.split_whitespace().any(|w| {
                            format!("{} {} {} {}", i.kind, i.name, i.group, i.description)
                                .to_lowercase()
                                .contains(w)
                        })
                })
                .map(|b| {
                    if filter.is_empty() {
                        // Whole library: names only, ports via get_block_type or a filter.
                        let i = &b.def.info;
                        let mut item = json!({"type": i.kind, "name": i.name, "group": i.group, "description": i.description});
                        // User blocks are marked, so the library can show them apart.
                        if lib.is_user(&i.kind) {
                            item["user"] = Value::Bool(true);
                        }
                        item
                    } else {
                        block_summary(b)
                    }
                })
                .collect();
            Ok(json!(list))
        }
        "get_block_type" => {
            let kind = s("type")?;
            let b = lib
                .get(&kind)
                .ok_or_else(|| format!("нет типа блока «{kind}»"))?;
            let mut v = block_summary(b);
            let docs = b.docs_path().and_then(|p| fs::read_to_string(p).ok());
            v["docs"] = json!(docs);
            v["has_wasm"] = json!(b.wasm_path().is_some());
            Ok(v)
        }
        "add_block" => {
            let kind = s("type")?;
            let wanted = args.get("id").and_then(Value::as_str).map(str::to_owned);
            let params = params_arg(args.get("params"))?;
            let sheet = args.get("sheet").and_then(Value::as_u64).unwrap_or(1) as u32;
            let xy = (
                args.get("x").and_then(Value::as_f64),
                args.get("y").and_then(Value::as_f64),
            );
            let placed = args.get("placed").and_then(Value::as_bool).unwrap_or(true);
            let mut new_id = String::new();
            ctx.edit(&mut |p| {
                let pos = match xy {
                    (Some(x), Some(y)) => BlockPos {
                        sheet,
                        x: px(x),
                        y: px(y),
                    },
                    _ => p.free_position(sheet),
                };
                let mut id = p.add_block(&lib, &kind, pos).map_err(|e| e.to_string())?;
                if let Some(w) = &wanted {
                    p.rename_block(&id, w).map_err(|e| e.to_string())?;
                    id = w.clone();
                }
                // A widget of the web page lives in the left panel until it is dragged out;
                // an unplaced tag waits in the tree the same way.
                if !placed || p.is_widget(&id) {
                    p.layout.blocks.remove(&id);
                } else {
                    crab_layout::place_free(p, &lib, &id);
                }
                for (name, value) in &params {
                    p.set_param(&lib, &id, name, value.clone())
                        .map_err(|e| e.to_string())?;
                }
                new_id = id;
                Ok(())
            })?;
            Ok(json!({"id": new_id, "check": report(ctx.project(), &lib)}))
        }
        "order_after" | "order_remove" => {
            let link = crab_core::OrderLink {
                after: s("after")?,
                before: s("before")?,
            };
            let add = name == "order_after";
            ctx.edit(&mut |p| {
                if add {
                    for end in [&link.after, &link.before] {
                        if p.logic.block(end).is_none() {
                            return Err(format!("нет блока «{end}»"));
                        }
                    }
                    if !p.logic.order.contains(&link) {
                        p.logic.order.push(link.clone());
                    }
                } else {
                    p.logic.order.retain(|o| *o != link);
                }
                Ok(())
            })?;
            Ok(ok(ctx, &lib))
        }
        "untangle_sheet" => {
            let sheet = args
                .get("sheet")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("нужен номер платы sheet")?;
            let mut moved = 0;
            ctx.edit(&mut |p| {
                moved = crab_layout::untangle_sheet(p, &lib, sheet);
                Ok(())
            })?;
            Ok(json!({"moved": moved, "check": report(ctx.project(), &lib)}))
        }
        "remove_block" => {
            let id = s("id")?;
            ctx.edit(&mut |p| {
                p.remove_block(&id).map_err(|e| e.to_string())?;
                p.release_unused_services(&lib).map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "move_block" => {
            let id = s("id")?;
            let x = px(args
                .get("x")
                .and_then(Value::as_f64)
                .ok_or("нужен числовой x")?);
            let y = px(args
                .get("y")
                .and_then(Value::as_f64)
                .ok_or("нужен числовой y")?);
            let sheet = args.get("sheet").and_then(Value::as_u64).map(|n| n as u32);
            ctx.edit(&mut |p| {
                if !p.logic.blocks.iter().any(|b| b.id == id) {
                    return Err(format!("нет блока «{id}»"));
                }
                let old = p.layout.blocks.get(&id).map_or(1, |b| b.sheet);
                p.layout.blocks.insert(
                    id.clone(),
                    BlockPos {
                        sheet: sheet.unwrap_or(old),
                        x,
                        y,
                    },
                );
                crab_layout::place_free(p, &lib, &id);
                Ok(())
            })?;
            Ok(ok(ctx, &lib))
        }
        "rename_block" => {
            let (id, new_id) = (s("id")?, s("new_id")?);
            ctx.edit(&mut |p| p.rename_block(&id, &new_id).map_err(|e| e.to_string()))?;
            Ok(ok(ctx, &lib))
        }
        "set_params" => {
            let id = s("id")?;
            let params = params_arg(args.get("params"))?;
            ctx.edit(&mut |p| {
                for (name, value) in &params {
                    p.set_param(&lib, &id, name, value.clone())
                        .map_err(|e| e.to_string())?;
                }
                Ok(())
            })?;
            Ok(ok(ctx, &lib))
        }
        "set_dashboard" => {
            let val = args.get("dashboard").cloned().unwrap_or(Value::Null);
            let next = if val.is_null() {
                None
            } else {
                if !val.is_object() {
                    return Err("dashboard должен быть объектом JSON или null".into());
                }
                let text = serde_json::to_string(&val).map_err(|e| e.to_string())?;
                if text.len() > 32767 {
                    return Err(format!(
                        "dashboard.json слишком большой ({} байт > 32767)",
                        text.len()
                    ));
                }
                Some(text)
            };
            ctx.edit(&mut |p| {
                p.dashboard = next.clone();
                Ok(())
            })?;
            Ok(json!({"saved": next.is_some()}))
        }
        "connect" => {
            let (from, to) = (port("from")?, port("to")?);
            ctx.edit(&mut |p| {
                p.connect(&lib, from.clone(), to.clone())
                    .map_err(|e| e.to_string())?;
                place_widget_by(p, &lib, &from.block, &to.block, true);
                place_widget_by(p, &lib, &to.block, &from.block, false);
                Ok(())
            })?;
            Ok(ok(ctx, &lib))
        }
        "swap_widget" => {
            let (id, with) = (s("id")?, s("with")?);
            let mut done = (String::new(), 0);
            ctx.edit(&mut |p| {
                done = p.swap_widget(&lib, &id, &with).map_err(|e| e.to_string())?;
                Ok(())
            })?;
            Ok(json!({"id": done.0, "removed_links": done.1, "check": report(ctx.project(), &lib)}))
        }
        "insert_block_in_link" => {
            let to = port("to")?;
            let existing = args.get("block").and_then(Value::as_str).map(str::to_owned);
            let kind = args.get("type").and_then(Value::as_str).map(str::to_owned);
            if existing.is_none() == kind.is_none() {
                return Err("нужен ровно один из аргументов: «block» или «type»".to_owned());
            }
            let mut result = (String::new(), "");
            ctx.edit(&mut |p| {
                let id = match (&existing, &kind) {
                    (Some(id), _) => id.clone(),
                    (None, Some(kind)) => {
                        let pos = p.free_position(1);
                        p.add_block(&lib, kind, pos).map_err(|e| e.to_string())?
                    }
                    (None, None) => unreachable!("checked above"),
                };
                let done = p
                    .insert_into_link(&lib, &id, &to)
                    .map_err(|e| e.to_string())?;
                let what = match done {
                    crab_core::Insert::Spliced { .. } => "spliced",
                    crab_core::Insert::Replaced { .. } => "replaced",
                    crab_core::Insert::Branch { .. } => "branch",
                };
                result = (id, what);
                Ok(())
            })?;
            Ok(json!({"id": result.0, "result": result.1, "check": report(ctx.project(), &lib)}))
        }
        "disconnect" => {
            let to = port("to")?;
            ctx.edit(&mut |p| {
                if p.disconnect(&to) {
                    Ok(())
                } else {
                    Err(format!("во вход {to} ничего не подано"))
                }
            })?;
            Ok(ok(ctx, &lib))
        }
        "set_wire_bend" => {
            let to = port("to")?;
            let x = args.get("x").and_then(Value::as_f64).map(|x| x as f32);
            if !ctx.project().logic.links.iter().any(|l| l.to == to) {
                return Err(format!("во вход {to} ничего не подано"));
            }
            ctx.edit(&mut |p| {
                p.set_wire_bend(&to, x);
                Ok(())
            })?;
            Ok(ok(ctx, &lib))
        }
        "set_wire_bend_y" => {
            let to = port("to")?;
            let y = args.get("y").and_then(Value::as_f64).map(|y| y as f32);
            if !ctx.project().logic.links.iter().any(|l| l.to == to) {
                return Err(format!("во вход {to} ничего не подано"));
            }
            ctx.edit(&mut |p| {
                p.set_wire_bend_y(&to, y);
                Ok(())
            })?;
            Ok(ok(ctx, &lib))
        }
        "set_input_const" => {
            let input = port("input")?;
            let value = match args.get("value") {
                None => return Err("нужен аргумент «value» (null убирает константу)".to_owned()),
                Some(Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value::<ParamValue>(v.clone())
                        .map_err(|e| format!("value: {e}"))?,
                ),
            };
            ctx.edit(&mut |p| {
                p.set_input_const(&lib, &input, value.clone())
                    .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "bind" => {
            let text = |key: &str| {
                args.get(key)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("нужен аргумент «{key}»"))
            };
            let (block, name) = (text("block")?, text("name")?);
            let var = match args.get("variable") {
                Some(Value::Null) => None,
                Some(Value::String(v)) => Some(v.clone()),
                _ => return Err("нужен аргумент «variable» (null снимает привязку)".to_owned()),
            };
            ctx.edit(&mut |p| {
                p.bind(&block, &name, var.as_deref())
                    .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "set_param_input" => {
            let (block, param) = (s("block")?, s("param")?);
            let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
            ctx.edit(&mut |p| {
                p.set_param_input(&lib, &block, &param, on)
                    .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "invert_port" => {
            let target = port("port")?;
            let output = args
                .get("output")
                .and_then(Value::as_bool)
                .ok_or("нужен аргумент «output»: true — выход, false — вход")?;
            let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
            ctx.edit(&mut |p| {
                p.set_port_inverted(&lib, &target, output, on)
                    .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "set_variable" => {
            let name = s("name")?;
            let ty: VarType = serde_json::from_value(args.get("type").cloned().unwrap_or_default())
                .map_err(|_| {
                    "type: тип переменной (bool, byte, int, long, float, double, String…)"
                        .to_owned()
                })?;
            let init = match args.get("init") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value::<ParamValue>(v.clone()).map_err(|e| e.to_string())?,
                ),
            };
            let var = Var {
                name: args
                    .get("rename_to")
                    .and_then(Value::as_str)
                    .unwrap_or(&name)
                    .to_owned(),
                ty,
                init,
                description: args
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                retain: args.get("retain").and_then(Value::as_bool).unwrap_or(false),
                service: false,
                settle_s: None,
                period_s: None,
            };
            let retain = args.get("retain").and_then(Value::as_bool);
            ctx.edit(&mut |p| {
                let result = if let Some(old) = p.logic.var(&name) {
                    // Omitted `retain` keeps the current setting.
                    let var = Var {
                        retain: retain.unwrap_or(old.retain),
                        service: old.service,
                        settle_s: old.settle_s,
                        period_s: old.period_s,
                        ..var.clone()
                    };
                    p.update_var(&name, var)
                } else {
                    p.add_var(var.clone())
                };
                result.map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "remove_variable" => {
            let name = s("name")?;
            ctx.edit(&mut |p| p.remove_var(&name).map_err(|e| e.to_string()))?;
            Ok(ok(ctx, &lib))
        }
        "set_expander" => {
            let id = s("id")?;
            let old = ctx.project().logic.expander(&id).cloned();
            let chip = match args.get("chip") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value::<ExpanderChip>(v.clone())
                        .map_err(|_| "chip: pcf8574, pcf8574a или pcf8575".to_owned())?,
                ),
            };
            let int = |key: &str| args.get(key).and_then(Value::as_i64);
            let mut e = match &old {
                Some(e) => e.clone(),
                None => {
                    let chip = chip.unwrap_or_default();
                    Expander::new(&id, chip, Expander::default_address(chip))
                }
            };
            if let Some(chip) = chip.filter(|c| *c != e.chip) {
                e.chip = chip;
                if !chip.addresses().contains(&e.address) {
                    e.address = Expander::default_address(chip);
                }
            }
            if let Some(a) = int("address") {
                e.address = u8::try_from(a).map_err(|_| "address: число 32–63".to_owned())?;
            }
            if let Some(v) = int("sda") {
                e.sda = v;
            }
            if let Some(v) = int("scl") {
                e.scl = v;
            }
            if let Some(period) = args.get("period").and_then(Value::as_str) {
                e.period = period.to_owned();
            }
            if let (Some(_), Some(name)) = (&old, args.get("rename_to").and_then(Value::as_str)) {
                e.id = name.to_owned();
            }
            ctx.edit(&mut |p| {
                match &old {
                    Some(_) => p.update_expander(&id, e.clone()),
                    None => p.add_expander(e.clone()),
                }
                .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "remove_expander" => {
            let id = s("id")?;
            ctx.edit(&mut |p| p.remove_expander(&id).map_err(|e| e.to_string()))?;
            Ok(ok(ctx, &lib))
        }
        "place_on_expander" => {
            let block = s("block")?;
            let target = match args.get("expander") {
                Some(Value::Null) => None,
                Some(Value::String(name)) => {
                    let pin = args
                        .get("pin")
                        .and_then(Value::as_i64)
                        .ok_or("нужен аргумент «pin»: номер вывода расширителя")?;
                    Some((name.clone(), pin))
                }
                _ => {
                    return Err("нужен аргумент «expander» (null снимает с расширителя)".to_owned())
                }
            };
            ctx.edit(&mut |p| {
                let target = target.as_ref().map(|(name, pin)| (name.as_str(), *pin));
                p.set_block_expander(&lib, &block, target)
                    .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "add_variable_block" => {
            let var = s("var")?;
            let write = args.get("write").and_then(Value::as_bool).unwrap_or(false);
            let sheet = args.get("sheet").and_then(Value::as_u64).unwrap_or(1) as u32;
            let xy = (
                args.get("x").and_then(Value::as_f64),
                args.get("y").and_then(Value::as_f64),
            );
            let mut new_id = String::new();
            ctx.edit(&mut |p| {
                let pos = match xy {
                    (Some(x), Some(y)) => BlockPos {
                        sheet,
                        x: px(x),
                        y: px(y),
                    },
                    _ => p.free_position(sheet),
                };
                new_id = p
                    .add_var_block(&var, write, pos)
                    .map_err(|e| e.to_string())?;
                Ok(())
            })?;
            Ok(json!({"id": new_id, "check": report(ctx.project(), &lib)}))
        }
        "set_var_write_enable" => {
            let block = s("block")?;
            let on = args
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| "нужен логический аргумент «on»".to_owned())?;
            ctx.edit(&mut |p| {
                p.set_var_write_enable(&lib, &block, on)
                    .map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "delete_from_sheet" => {
            let id = s("id")?;
            ctx.edit(&mut |p| {
                let kind = p
                    .logic
                    .block(&id)
                    .ok_or_else(|| format!("нет блока «{id}»"))?
                    .kind
                    .clone();
                let tag = p.logic.tag_of(&id).to_owned();
                if SERVICE_KINDS.contains(&kind.as_str()) {
                    p.take_service_off_board(&id).map_err(|e| e.to_string())?;
                } else if is_board_tag(p, &lib, &tag) || p.is_widget(&id) {
                    p.take_off_board(&id).map_err(|e| e.to_string())?;
                } else {
                    // A display takes its menu blocks with it.
                    if is_display(&kind) {
                        for menu in menus_of(p, &id) {
                            p.remove_block(&menu).map_err(|e| e.to_string())?;
                        }
                    }
                    p.remove_block(&id).map_err(|e| e.to_string())?;
                }
                p.release_unused_services(&lib).map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "place_on_sheet" => {
            let id = s("id")?;
            let sheet = args
                .get("sheet")
                .and_then(Value::as_u64)
                .ok_or("нужен целый номер платы sheet")? as u32;
            let x = px(args
                .get("x")
                .and_then(Value::as_f64)
                .ok_or("нужен числовой x")?);
            let y = px(args
                .get("y")
                .and_then(Value::as_f64)
                .ok_or("нужен числовой y")?);
            let mut placed = String::new();
            ctx.edit(&mut |p| {
                if p.logic.block(&id).is_none() {
                    return Err(format!("нет блока «{id}»"));
                }
                let pos = BlockPos { sheet, x, y };
                let tag = p.logic.tag_of(&id).to_owned();
                // A tag already on the sheets gets one more image; otherwise the block itself is placed.
                let on_sheet = std::iter::once(tag.as_str())
                    .chain(p.logic.tag_copies(&tag))
                    .any(|b| p.layout.blocks.contains_key(b));
                if is_board_tag(p, &lib, &tag) && (on_sheet || p.is_widget(&tag)) {
                    placed = p.add_tag_copy(&tag, pos).map_err(|e| e.to_string())?;
                } else {
                    p.layout.blocks.insert(id.clone(), pos);
                    placed = id.clone();
                }
                Ok(())
            })?;
            Ok(json!({"id": placed, "check": report(ctx.project(), &lib)}))
        }
        "remove_tag" => {
            let id = s("id")?;
            ctx.edit(&mut |p| {
                if p.logic.block(&id).is_none() {
                    return Err(format!("нет блока «{id}»"));
                }
                let tag = p.logic.tag_of(&id).to_owned();
                if !is_board_tag(p, &lib, &tag) {
                    return Err(format!("«{id}» не тег: у него нет вывода на плату"));
                }
                p.remove_tag(&id).map_err(|e| e.to_string())
            })?;
            Ok(ok(ctx, &lib))
        }
        "check" => Ok(report(ctx.project(), &lib)),
        "build" => {
            let debug = args.get("debug").and_then(Value::as_bool).unwrap_or(false);
            let store = LocalValues::open_default().map_err(|e| e.to_string())?;
            let project = crab_codegen::prepare(&ctx.project().with_local(&lib, &store), &lib);
            let mut program = Program::build(&project, &lib).map_err(|e| e.to_string())?;
            program
                .auto_group_for_board(debug)
                .map_err(|e| e.to_string())?;
            let mut modules = Vec::new();
            for sheet in program.sheets() {
                let module = program
                    .wasm_module_with(sheet, debug)
                    .map_err(|e| format!("лист {sheet}: {e}"))?;
                modules.push(json!({
                    "sheet": sheet,
                    "name": module.name,
                    "wasm_bytes": module.wasm.len(),
                    "needs": module.needs,
                }));
            }
            Ok(json!({"modules": modules}))
        }
        "upload" => {
            let debug = args.get("debug").and_then(Value::as_bool).unwrap_or(false);
            let port =
                folder::project_port(ctx.project(), args.get("port").and_then(Value::as_str))?;
            Ok(json!({"result": ctx.upload_modules(port, debug)?}))
        }
        "read_live_values" => {
            let values: Vec<Value> = ctx
                .live_values()?
                .into_iter()
                .map(
                    |(name, value, forced)| json!({"name": name, "value": value, "forced": forced}),
                )
                .collect();
            Ok(json!(values))
        }
        "create_block_type" => {
            let kind = s("type")?;
            create_block_type(
                ctx,
                &kind,
                &s("block_toml")?,
                &s("wasm_base64")?,
                args.get("docs").and_then(Value::as_str),
            )?;
            Ok(json!({"created": kind}))
        }
        "batch" => batch(ctx, args.get("commands")),
        other => Err(format!("неизвестная команда «{other}»")),
    }
}

/// The project as a batch of commands changes it: every edit lands on this copy, the real
/// context gets the result as one edit (one undo step in the editor).
struct BatchContext {
    project: Project,
    library: Library,
    library_dir: std::path::PathBuf,
}

impl Context for BatchContext {
    fn project(&self) -> &Project {
        &self.project
    }

    fn library(&self) -> &Library {
        &self.library
    }

    fn library_dir(&self) -> std::path::PathBuf {
        self.library_dir.clone()
    }

    fn edit(
        &mut self,
        edit: &mut dyn FnMut(&mut Project) -> Result<(), String>,
    ) -> Result<(), String> {
        // All or nothing for each command, as in the real contexts.
        let mut p = self.project.clone();
        edit(&mut p)?;
        self.project = p;
        Ok(())
    }

    fn upload_modules(&mut self, _: Option<String>, _: bool) -> Result<String, String> {
        Err("заливку нельзя выполнять в пачке команд".into())
    }

    fn live_values(&mut self) -> Result<Vec<(String, String, bool)>, String> {
        Err("живые значения нельзя читать в пачке команд".into())
    }

    fn reload_library(&mut self) -> Result<(), String> {
        Err("библиотеку нельзя менять в пачке команд".into())
    }
}

/// Runs `commands` (`[{"name", "args"}]`) one after another as one edit: if one fails, nothing
/// is changed. Returns the results of the commands in order.
fn batch(ctx: &mut dyn Context, commands: Option<&Value>) -> Result<Value, String> {
    // Commands that write files or talk to the board cannot be undone with the project.
    const OUTSIDE: [&str; 7] = [
        "batch",
        "create_block_type",
        "build_panel",
        "save_panel_element",
        "remove_panel_element",
        "upload",
        "read_live_values",
    ];
    let commands = commands
        .and_then(Value::as_array)
        .ok_or("нужен аргумент «commands»: список команд {name, args}")?;
    for (n, c) in commands.iter().enumerate() {
        let name = c
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("команда {}: нет «name»", n + 1))?;
        if OUTSIDE.contains(&name) {
            return Err(format!(
                "команда {} «{name}» не меняет проект и в пачку не входит: вызовите её отдельно",
                n + 1
            ));
        }
    }
    let mut inner = BatchContext {
        project: ctx.project().clone(),
        library: ctx.library().clone(),
        library_dir: ctx.library_dir(),
    };
    let mut results = Vec::with_capacity(commands.len());
    for (n, c) in commands.iter().enumerate() {
        let name = c["name"].as_str().unwrap_or_default();
        let args = c.get("args").cloned().unwrap_or_else(|| json!({}));
        let result = call(&mut inner, name, &args)
            .map_err(|e| format!("команда {} «{name}»: {e}", n + 1))?;
        results.push(result);
    }
    if inner.project != *ctx.project() {
        let done = inner.project;
        ctx.edit(&mut |p| {
            *p = done.clone();
            Ok(())
        })?;
    }
    Ok(json!({"results": results}))
}

fn ok(ctx: &dyn Context, lib: &Library) -> Value {
    json!({"ok": true, "check": report(ctx.project(), lib)})
}

/// Network services: they leave the sheet, keep their settings in the project.
const SERVICE_KINDS: [&str; 12] = [
    "wifi",
    "ethernet",
    "mqtt",
    "mqtt_publish",
    "mqtt_subscribe",
    "web_ui",
    "zigbee_join",
    "lora_e220",
    "lora_point",
    "lora_centre",
    "uart_read",
    "uart_send",
];

/// Displays: their menu blocks are removed with them.
const DISPLAY_KINDS: [&str; 2] = ["oled", "lcd"];

/// Kind of the menu blocks of a display.
const MENU_KIND: &str = "menu";

fn is_display(kind: &str) -> bool {
    DISPLAY_KINDS.contains(&kind)
}

/// Whether `tag` is an input or output of the board that lives in the tree and on the sheets:
/// a widget, or a block with a board pin (a display is not one).
fn is_board_tag(p: &Project, lib: &Library, tag: &str) -> bool {
    p.is_widget(tag)
        || p.logic
            .block(tag)
            .is_some_and(|b| !is_display(&b.kind) && p.is_tag(lib, tag))
}

/// Ids of the menu blocks that belong to the display `display`.
fn menus_of(p: &Project, display: &str) -> Vec<String> {
    p.logic
        .blocks
        .iter()
        .filter(|b| {
            b.kind == MENU_KIND
                && matches!(b.params.get("display"), Some(ParamValue::Text(t)) if t == display)
        })
        .map(|b| b.id.clone())
        .collect()
}

/// Pins taken by blocks and, for a known chip, the free ones with their notes.
/// Expanders of the project with the pins other blocks hold, for the model to pick a free one.
fn expanders(project: &Project, lib: &Library) -> Value {
    let list: Vec<Value> = project
        .logic
        .expanders
        .iter()
        .map(|e| {
            let taken: Vec<Value> = taken_pins(&project.logic, lib, &e.id, None)
                .into_iter()
                .map(|(pin, block)| json!({"pin": pin, "block": block}))
                .collect();
            json!({
                "id": e.id,
                "chip": e.chip.name(),
                "address": e.address,
                "pins": e.chip.pins(),
                "taken": taken,
            })
        })
        .collect();
    json!(list)
}

fn pins(project: &Project, lib: &Library) -> Value {
    let uses = pin_uses(&project.logic, lib);
    let used: Vec<Value> = uses
        .iter()
        .map(|u| json!({"gpio": u.gpio, "block": u.block, "param": u.param}))
        .collect();
    let Some(layout) = BoardLayout::of_board(&project.config.board, lib.boards()) else {
        return json!({"used": used});
    };
    let free: Vec<Value> = layout
        .pins()
        .iter()
        .filter(|p| !p.flash && !uses.iter().any(|u| u.gpio == p.gpio))
        .map(|p| {
            let mut pin = json!({"gpio": p.gpio, "notes": p.notes()});
            // A user board names its pins ("A1", "RS485 RX"): the model should use them.
            if !p.label.is_empty() {
                pin["label"] = json!(p.label);
            }
            pin
        })
        .collect();
    json!({"chip": layout.name(), "used": used, "free": free})
}

/// Check result in a compact form for the model: `errors` and `warnings` are
/// lists of `{kind, message}`, `kind` being the stable id of the problem class.
pub fn report(project: &Project, lib: &Library) -> Value {
    // Secrets kept outside the project take part in the check, as in generation.
    let project = &match LocalValues::open_default() {
        Ok(store) => project.with_local(lib, &store),
        Err(_) => project.clone(),
    };
    let mut r = crab_codegen::check_project(project, lib);
    r.diagnostics
        .extend(crab_layout::check_geometry(project, lib));
    let list = |sev: Severity| -> Vec<Value> {
        r.diagnostics
            .iter()
            .filter(|d| d.severity == sev)
            .map(|d| match &d.block {
                // The block lets the editor (and the model) go straight to the problem.
                Some(block) => json!({"kind": d.kind.id(), "message": d.message, "block": block}),
                None => json!({"kind": d.kind.id(), "message": d.message}),
            })
            .collect()
    };
    let order: Vec<&str> = if r.has_errors() {
        Vec::new()
    } else {
        r.order
            .iter()
            .map(|&i| project.logic.blocks[i].id.as_str())
            .collect()
    };
    json!({"errors": list(Severity::Error), "warnings": list(Severity::Warning), "order": order})
}

/// Ports and parameters that are present on each block instance (conditions
/// `when` evaluated), for drawing the block: id → {inputs, outputs, params}.
/// A widget linked in the constructor gets its block on the sheet of the other end: to the left
/// of it when the widget feeds it, to the right when it is fed.
fn place_widget_by(p: &mut Project, lib: &Library, widget: &str, other: &str, feeds: bool) {
    if !p.is_widget(widget) || p.layout.blocks.contains_key(widget) {
        return;
    }
    let Some(at) = p.layout.blocks.get(other).copied() else {
        return;
    };
    let width = |id: &str| {
        p.logic.block(id).map_or(0, |b| {
            let def = lib.resolve(&p.logic, b).map(|l| &l.def);
            crab_layout::block_size(b, def).0
        })
    };
    let x = if feeds {
        at.x - width(widget) - 60
    } else {
        at.x + width(other) + 60
    };
    p.layout
        .blocks
        .insert(widget.to_owned(), BlockPos { x, ..at });
    crab_layout::place_free(p, lib, widget);
}

fn block_view(p: &Project, lib: &Library) -> Value {
    let mut view = serde_json::Map::new();
    for b in &p.logic.blocks {
        // `resolve`, not `get`: variable blocks are not in the library, their ports follow the variable.
        let Some(def) = lib.resolve(&p.logic, b).map(|l| &l.def) else {
            continue;
        };
        let port = |d: &crab_core::PortDef| json!({"name": d.name, "label": d.label, "type": d.ty, "default": d.default});
        // What the block is, for lists that name it: its variable, widget caption or type name.
        let title = match (b.var_name(), b.params.get("caption")) {
            (Some(var), _) => var,
            (None, Some(ParamValue::Text(t))) if !t.trim().is_empty() => t,
            _ => &def.info.name,
        };
        // The sheet of the block, for lists grouped by board; none for a block without a place.
        let board = p.layout.blocks.get(&b.id).map(|pos| {
            match p.layout.sheets.iter().find(|s| s.number == pos.sheet) {
                Some(s) if !s.name.is_empty() => format!("Плата {}: {}", pos.sheet, s.name),
                _ => format!("Плата {}", pos.sheet),
            }
        });
        view.insert(
            b.id.clone(),
            json!({
                "title": title,
                "board": board,
                "inputs": def.active_inputs(&b.params).map(port).collect::<Vec<_>>(),
                "outputs": def.active_outputs(&b.params).map(port).collect::<Vec<_>>(),
                "params": def.active_params(&b.params).map(|d| &d.name).collect::<Vec<_>>(),
            }),
        );
    }
    Value::Object(view)
}

fn block_summary(b: &LibraryBlock) -> Value {
    let d = &b.def;
    let ports = |ps: &Vec<crab_core::PortDef>| -> Vec<Value> {
        ps.iter()
            .map(|p| json!({"name": p.name, "label": p.label, "type": p.ty, "default": p.default, "description": p.description}))
            .collect()
    };
    json!({
        "type": d.info.kind,
        "name": d.info.name,
        "group": d.info.group,
        "description": d.info.description,
        "inputs": ports(&d.inputs),
        "outputs": ports(&d.outputs),
        "params": d.params.iter().map(|p| json!({
            "name": p.name, "label": p.label, "kind": p.kind, "default": p.default,
            "min": p.min, "max": p.max, "description": p.description, "choices": p.choices
        })).collect::<Vec<_>>(),
    })
}

/// `{"pin": 4, "time": "5s", "b": null}` → parameter edits (`None` = default).
fn params_arg(v: Option<&Value>) -> Result<Vec<(String, Option<ParamValue>)>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let obj = v.as_object().ok_or("params должен быть объектом")?;
    obj.iter()
        .map(|(k, v)| {
            let value = if v.is_null() {
                None
            } else {
                Some(
                    serde_json::from_value::<ParamValue>(v.clone())
                        .map_err(|e| format!("{k}: {e}"))?,
                )
            };
            Ok((k.clone(), value))
        })
        .collect()
}

fn create_block_type(
    ctx: &mut dyn Context,
    kind: &str,
    block_toml: &str,
    wasm_base64: &str,
    docs: Option<&str>,
) -> Result<(), String> {
    let lib_dir = ctx.library_dir();
    if !crab_core::ident::is_valid_ident(kind) {
        return Err(format!("недопустимое имя типа «{kind}»"));
    }
    if ctx.library().is_builtin(kind) {
        return Err(format!(
            "тип «{kind}» занят встроенным блоком, встроенные блоки менять нельзя; выберите другое имя"
        ));
    }
    if ctx.library().is_user(kind) {
        return Err(format!("тип «{kind}» уже есть; выберите другое имя"));
    }
    let wasm = decode_base64(wasm_base64).ok_or("wasm_base64: это не base64")?;
    // Validate in memory first, so a broken block never lands in the library.
    let def: crab_core::BlockDef =
        toml::from_str(block_toml).map_err(|e| format!("block.toml: {e}"))?;
    def.validate(kind).map_err(|e| format!("block.toml: {e}"))?;
    // The group becomes the section and folders of the user library
    // (`Насосы/Управление`); an unusable group puts the block in the root.
    let parts: Vec<&str> = def.info.group.split('/').map(str::trim).collect();
    let folder = if parts
        .iter()
        .all(|p| crab_core::library::is_valid_folder_name(p))
    {
        parts.iter().fold(lib_dir.clone(), |d, p| d.join(p))
    } else {
        lib_dir.clone()
    };
    let dir = folder.join(kind);
    if dir.exists() {
        return Err(format!("тип «{kind}» уже есть; выберите другое имя"));
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let write =
        |file: &str, data: &[u8]| fs::write(dir.join(file), data).map_err(|e| e.to_string());
    write(BLOCK_FILE, block_toml.as_bytes())?;
    write(WASM_FILE, &wasm)?;
    if let Some(docs) = docs {
        write(DOCS_FILE, docs.as_bytes())?;
    }
    // The same check as `crablogic block check`: a block that does not pass never stays.
    let check = crab_codegen::check_block(&dir, ctx.library());
    if check.has_errors() {
        let _ = fs::remove_dir_all(&dir);
        let errors: Vec<String> = check
            .diags
            .iter()
            .filter(|d| d.severity == crab_core::Severity::Error)
            .map(|d| format!("{}: {} ({})", d.code, d.message, d.hint))
            .collect();
        return Err(format!(
            "block.wasm не прошёл проверку: {}",
            errors.join("; ")
        ));
    }
    ctx.reload_library()
}

/// Standard base64 (`+/`, with or without `=` padding); `None` for anything else. Spaces and line
/// breaks are skipped.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// A coordinate given by a command (JSON number) as whole pixels on the sheet.
#[allow(clippy::cast_possible_truncation)]
fn px(v: f64) -> i32 {
    v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}
