//! Commands for the electrical panel (`specs/electrical-schematics`, task 10): read the panel,
//! add, change and remove devices, bind them to the inputs and outputs of the project, build the
//! documentation. The same commands serve the chat and the MCP server.

use crab_core::{
    check_panel, link_bus, link_device, panel_tags, rebind_device, split_part, symbol_key,
    ContactForm, Device, DeviceKind, Library, Panel, Project, Severity, SheetId, Supply, WireLink,
    MAX_SHEETS,
};
use crab_schematic::{build_document_in, Format, Lang, BOARD};
use serde_json::{json, Map, Value};

use crate::{Context, Tool};

/// Names of the panel commands.
pub const NAMES: [&str; 18] = [
    "get_panel",
    "list_panel_elements",
    "add_panel_module",
    "add_panel_device",
    "set_panel_device",
    "reconnect_panel_device",
    "move_panel_symbol",
    "link_panel_terminals",
    "place_panel_device",
    "set_panel_text",
    "remove_panel_device",
    "set_panel_supply",
    "set_panel_format",
    "rename_panel_by_sheets",
    "reset_panel_layout",
    "save_panel_element",
    "remove_panel_element",
    "build_panel",
];

pub fn tools() -> Vec<Tool> {
    let kinds = [
        "feed",
        "breaker",
        "rcd",
        "psu",
        "contactor",
        "relay",
        "motor",
        "load",
        "terminal",
        "sensor",
        "button",
        "aux",
    ];
    let text = |d: &str| json!({"type": "string", "description": d});
    let fields = json!({
        "rating": text("номинал для чертежа и спецификации, например «C16» или «24 В, 5 А»"),
        "part": text("артикул, вводится вручную"),
        "comment": text("свободный комментарий к устройству, например «насос подпитки»: показывается рядом с обозначением в списках «Питается от»; пустая строка очищает"),
        "bind": text("вход или выход проекта: имя тега или «блок.порт»; у контактора и реле — выход, у датчика и кнопки — вход"),
        "load": text("обозначение устройства, которое это коммутирует или питает (у контактора K1 — M1)"),
        "of": text("для kind=aux: обозначение аппарата (реле, модуль, автомат, УЗО; не контактор), которому принадлежит доп. контакт, при смене контакт переименуется в «<аппарат>_<n>»; для kind=contactor: катушка (реле или контактор), чьи это главные контакты, устройство переименуется в «<катушка>.<n>»; для kind=sensor: обозначение двигателя, температуру которого датчик меряет (термистор)"),
        "form": json!({"type": "string", "enum": ["no", "nc", "changeover"], "description": "только для kind=aux: no — замыкающий (клеммы 13-14), nc — размыкающий (21-22), changeover — переключающий (11-12-14)"}),
        "series": text("только для kind=aux: обозначение контактора или реле, в цепи катушки которого контакт стоит последовательно; пусто — контакт идёт на вход платы (bind); тогда bind очищается"),
        "from": text("обозначение источника, от которого питается ещё одно устройство, если источник уже питает другое по полю load (ветвление линии; точка соединения рисуется на листе сама); пусто — питается как обычно"),
        "poles": json!({"type": ["integer", "null"], "description": "число полюсов автомата, УЗО, контактора или реле: 1 или 2 при 230 В, 3 или 4 при 400 В; null — все проводники питания"}),
    });
    let with = |extra: Value| {
        let mut props = fields.as_object().cloned().unwrap_or_default();
        props.extend(extra.as_object().cloned().unwrap_or_default());
        Value::Object(props)
    };
    vec![
        Tool {
            name: "get_panel",
            description: "Прочитать электрический щит: питание, устройства, номера проводов, свободные входы и выходы проекта, к которым можно привязать устройства, и результат проверки щита. Проверка щита отдельная от проверки схемы и сборку не блокирует.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "list_panel_elements",
            description: "Свои элементы щита (модули: терморегулятор, преобразователь…): библиотека `library/panel`, `user_library/panel` и копии в проекте. Для каждого: id, название, буквы обозначения, поля данных и группы выводов (подпись, тип power/bus/inputs/outputs/plain, сторона, имена выводов); провода к модулю тянутся к этим выводам: link_panel_terminals с «A1:L».",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "add_panel_module",
            description: "Добавить в щит модуль из своего элемента (см. list_panel_elements). Без id обозначение даётся по буквам элемента (A1, A2…). data — значения полей данных элемента. Модуль не входит в цепочку питания: его ставят на лист place_panel_device и соединяют проводами link_panel_terminals. Копия элемента кладётся в проект.",
            input_schema: json!({"type": "object", "properties": {
                "element": {"type": "string", "description": "id элемента"},
                "id": {"type": "string", "description": "обозначение без тире: A1; буквы, цифры, _ и -"},
                "data": {"type": "object", "description": "значения полей данных: {\"article\": \"ТРМ-202\"}"},
            }, "required": ["element"]}),
        },
        Tool {
            name: "add_panel_device",
            description: "Добавить устройство в щит. Без id обозначение даётся само по виду (K1, Q1, M1…). Привязка bind — только для контактора, реле, датчика, кнопки и доп. контакта; load — что коммутирует или питает устройство. Доп. контакт (kind=aux) — обязательно of; без id обозначение вида Q1_1.",
            input_schema: json!({"type": "object", "properties": with(json!({
                "kind": {"type": "string", "enum": kinds, "description": "вид устройства"},
                "id": text("обозначение без тире: K1, Q1; буквы, цифры, _ и -"),
            })), "required": ["kind"]}),
        },
        Tool {
            name: "set_panel_device",
            description: "Изменить устройство щита. Указанные поля заменяются; пустая строка или null очищает номинал, артикул, комментарий, привязку и load. new_id переименовывает устройство, ссылки load и номера проводов следуют за ним.",
            input_schema: json!({"type": "object", "properties": with(json!({
                "id": text("обозначение устройства"),
                "new_id": text("новое обозначение"),
                "kind": {"type": "string", "enum": kinds},
                "data": {"type": "object", "description": "для модуля: значения полей данных его элемента; указанные поля заменяются, пустая строка очищает поле"},
            })), "required": ["id"]}),
        },
        Tool {
            name: "reconnect_panel_device",
            description: "Изменить настоящую связь устройства щита с проверкой (в отличие от set_panel_device, который записывает поля как есть): кто его питает (fed_by), ветка линии другого устройства (branch_of), вход или выход проекта, к которому оно привязано (bind), или отключить от питания (disconnected). Пустая строка или null в fed_by подключают напрямую от ввода; disconnected: true оставляет устройство свободным без питания. Все изменения одним шагом: при отказе не меняется ничего. Возвращается результат проверки щита.",
            input_schema: json!({"type": "object", "properties": {
                "id": text("обозначение устройства"),
                "fed_by": {"type": ["string", "null"], "description": "обозначение аппарата, который питает устройство; null — подключить напрямую от ввода"},
                "disconnected": {"type": "boolean", "description": "true — отключить устройство от питания (оставить свободным, не на шинах ввода)"},
                "branch_of": {"type": ["string", "null"], "description": "обозначение устройства, линию которого устройство разветвляет; null — снять ветку"},
                "bind": {"type": ["string", "null"], "description": "вход или выход проекта: имя тега или «блок.порт»; null — снять привязку"},
            }, "required": ["id"]}),
        },
        Tool {
            name: "move_panel_symbol",
            description: "Сдвинуть условное изображение устройства на листах щита относительно его автоматического места; связи, зоны и перекрёстные ссылки следуют за ним. reset: true возвращает изображение на автоматическое место.",
            input_schema: json!({"type": "object", "properties": {
                "id": text("обозначение устройства"),
                "view": {"type": "string", "enum": ["power", "control"], "description": "power — силовая часть, control — цепи управления; по умолчанию power"},
                "dx_mm": {"type": "number", "description": "сдвиг вправо в мм (отрицательный — влево); задаётся абсолютно, а не прибавляется"},
                "dy_mm": {"type": "number", "description": "сдвиг вниз в мм (отрицательный — вверх); задаётся абсолютно, а не прибавляется"},
                "reset": {"type": "boolean", "description": "true — вернуть на автоматическое место, dx_mm и dy_mm не учитываются"},
            }, "required": ["id"]}),
        },
        Tool {
            name: "link_panel_terminals",
            description: "Провести провод вручную между двумя выводами щита: K1:A2, A1:IO5 (вывод платы), bus:L1 (линия питания). Провод заменяет автоматический на этих выводах. remove: true — удалить такой провод (порядок концов не важен). Возвращается результат проверки щита.",
            input_schema: json!({"type": "object", "properties": {
                "from": text("первый вывод: устройство:вывод"),
                "to": text("второй вывод: устройство:вывод или bus:линия"),
                "remove": {"type": "boolean", "description": "true — удалить провод; по умолчанию добавить"},
            }, "required": ["from", "to"]}),
        },
        Tool {
            name: "place_panel_device",
            description: "Поставить устройство щита на лист вручную (или часть устройства, например K1/coil) в мм от левого верхнего угла листа. remove: true — убрать с листа; устройство остаётся в щите. Лист: power:0, control:1 или free:2.",
            input_schema: json!({"type": "object", "properties": {
                "id": text("обозначение устройства или части, например K1 или K1/coil"),
                "sheet": text("лист: power:N, control:N или free:N"),
                "x_mm": {"type": "number", "description": "положение по горизонтали на листе, мм"},
                "y_mm": {"type": "number", "description": "положение по вертикали на листе, мм"},
                "remove": {"type": "boolean", "description": "true — убрать устройство с листа"},
            }, "required": ["id"]}),
        },
        Tool {
            name: "reset_panel_layout",
            description: "Сбросить ручную раскладку листов щита: символы и провода встанут по умолчанию. Логику щита и устройства не меняет.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "save_panel_element",
            description: "Сохранить элемент щита в библиотеку проекта (модуль с обозначением и данными). Нужен name; id и prefix (буквенная часть обозначения, по умолчанию A) берутся, если не заданы; group — группа в палитре. Возвращает сохранённый элемент.",
            input_schema: json!({"type": "object", "properties": {
                "name": text("название элемента"),
                "id": text("идентификатор элемента; без него строится из названия"),
                "prefix": text("буквенная часть обозначения, по умолчанию A"),
                "group": text("группа в палитре"),
            }, "required": ["name"]}),
        },
        Tool {
            name: "remove_panel_element",
            description: "Удалить элемент щита из библиотеки проекта по id. Устройства, которые на него ссылаются, этим не удаляются.",
            input_schema: json!({"type": "object", "properties": {"id": text("id элемента")}, "required": ["id"]}),
        },
        Tool {
            name: "rename_panel_by_sheets",
            description: "Переименовать устройства щита по обозначениям листов (как их пишет схема: Q4.1, K1/coil). Меняет имена в проекте; ручную раскладку листов переносит на новые обозначения. Возвращает число переименованных и результат проверки щита.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        Tool {
            name: "set_panel_text",
            description: "Свободная надпись на листе щита (несколько строк, без поворота): без text_id — новая надпись (нужны sheet, x_mm, y_mm, text), с text_id — изменить указанные поля, remove: true — удалить. Положение — левый верхний угол первой строки в мм от левого верхнего угла листа. Надписи видны в get_panel (texts) и попадают в PDF.",
            input_schema: json!({"type": "object", "properties": {
                "text_id": {"type": "integer", "description": "номер надписи (text_id из get_panel); без него создаётся новая"},
                "sheet": text("лист: power:N, control:N или free:N"),
                "x_mm": {"type": "number", "description": "положение по горизонтали, мм"},
                "y_mm": {"type": "number", "description": "положение по вертикали, мм"},
                "text": text("текст; строки разделяются \\n"),
                "size": {"type": "number", "description": "размер шрифта от 6 до 60 (обычный текст листа — 17)"},
                "bold": {"type": "boolean", "description": "жирный"},
                "remove": {"type": "boolean", "description": "true — удалить надпись text_id"},
            }}),
        },
        Tool {
            name: "remove_panel_device",
            description: "Удалить устройство из щита; ссылки load на него очищаются.",
            input_schema: json!({"type": "object", "properties": {"id": text("обозначение")}, "required": ["id"]}),
        },
        Tool {
            name: "set_panel_supply",
            description: "Питание щита: dc24 (24 В постоянного), ac230 (230 В, одна фаза) или ac400 (400 В, три фазы).",
            input_schema: json!({"type": "object", "properties": {
                "supply": {"type": "string", "enum": ["dc24", "ac230", "ac400"]}
            }, "required": ["supply"]}),
        },
        Tool {
            name: "set_panel_format",
            description: "Формат листов щита: a3 (420 × 297 мм, по умолчанию) или a4 (297 × 210 мм).",
            input_schema: json!({"type": "object", "properties": {
                "format": {"type": "string", "enum": ["a3", "a4"]}
            }, "required": ["format"]}),
        },
        Tool {
            name: "build_panel",
            description: "Собрать документацию щита в PDF: титульный лист, силовая часть, цепи управления, перечень клемм, перечень проводов, спецификация. Номера проводов запоминаются в проекте. Файл по умолчанию `<имя проекта>_panel.pdf` рядом с проектом. Ошибки щита перечислены в ответе, но сборку не останавливают.",
            input_schema: json!({"type": "object", "properties": {
                "lang": {"type": "string", "enum": ["ru", "en"], "description": "язык подписей, по умолчанию ru"},
                "format": {"type": "string", "enum": ["a3", "a4"], "description": "формат листов, по умолчанию a3"},
                "out": {"type": "string", "description": "путь файла PDF"}
            }}),
        },
    ]
}

/// The check of the panel in the form of the other reports: `errors` and `warnings`.
pub fn report(project: &Project, lib: &Library) -> Value {
    let r = check_panel(project, lib);
    let list = |sev: Severity| -> Vec<Value> {
        r.diagnostics
            .iter()
            .filter(|d| d.severity == sev)
            .map(|d| json!({"kind": d.kind.id(), "message": d.message}))
            .collect()
    };
    json!({"errors": list(Severity::Error), "warnings": list(Severity::Warning)})
}

fn read(project: &Project, lib: &Library) -> Value {
    let panel = &project.panel;
    let free: Vec<Value> = panel_tags(project, lib)
        .into_iter()
        .filter(|t| {
            !panel
                .devices
                .iter()
                .any(|d| d.bind.split('.').next() == Some(t.name.as_str()))
        })
        .map(|t| json!({"name": t.name, "direction": if t.input { "input" } else { "output" }, "digital": t.digital}))
        .collect();
    // Moved symbols; the bus and label offsets belong to the wires, not to the devices.
    let layout: Vec<Value> = project
        .panel_layout
        .symbols
        .iter()
        .filter(|(key, _)| {
            !key.starts_with("bus:") && !key.starts_with("label:") && !key.starts_with("text:")
        })
        .map(|(key, s)| json!({"key": key, "dx_mm": s.dx / 4.0, "dy_mm": s.dy / 4.0}))
        .collect();
    json!({
        "supply": panel.supply,
        "format": if project.panel_layout.format.is_empty() {
            "a3"
        } else {
            project.panel_layout.format.as_str()
        },
        "devices": panel.devices,
        "elements": panel.elements,
        "wire_numbers": panel.wire_numbers,
        "free_tags": free,
        "links": panel.links,
        "layout": layout,
        "texts": texts(project),
        "check": report(project, lib),
    })
}

/// The free texts of the sheets in millimetres, where they are drawn (with the offset by hand).
fn texts(project: &Project) -> Vec<Value> {
    let layout = &project.panel_layout;
    layout
        .texts
        .iter()
        .map(|t| {
            let (dx, dy) = layout.shift(&t.key());
            json!({
                "text_id": t.id,
                "sheet": t.sheet.to_string(),
                "x_mm": (t.x + dx) / 4.0,
                "y_mm": (t.y + dy) / 4.0,
                "text": t.text,
                "size": t.size,
                "bold": t.bold,
            })
        })
        .collect()
}

/// A text argument: `None` if absent, `Some("")` for null (clear).
fn text(args: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(String::new())),
        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(format!("аргумент «{key}» должен быть строкой")),
    }
}

/// A connection argument that may be cleared: `None` if absent, `Some(None)` for null or an
/// empty string, `Some(Some(name))` otherwise.
fn opt_text(args: &Map<String, Value>, key: &str) -> Result<Option<Option<String>>, String> {
    Ok(text(args, key)?.map(|s| (!s.is_empty()).then_some(s)))
}

/// Largest offset of a symbol, in millimetres: more than the longest sheet (A3, 420 mm).
const MAX_SHIFT_MM: f64 = 1000.0;

/// A length in millimetres; absent or null counts as zero. Only numbers within
/// `±MAX_SHIFT_MM` are accepted.
fn millimetres(args: &Map<String, Value>, key: &str) -> Result<f32, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(0.0),
        Some(v) => v
            .as_f64()
            .filter(|x| x.abs() <= MAX_SHIFT_MM)
            .map(|x| x as f32)
            .ok_or_else(|| {
                format!("аргумент «{key}»: число миллиметров от −{MAX_SHIFT_MM} до {MAX_SHIFT_MM}")
            }),
    }
}

/// A flag argument; absent counts as `false`.
fn flag(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("аргумент «{key}» должен быть true или false")),
    }
}

fn kind(text: &str) -> Result<DeviceKind, String> {
    serde_json::from_value(json!(text)).map_err(|_| {
        format!(
            "нет вида устройства «{text}»: feed, breaker, rcd, fuse, switch, psu, contactor, relay, motor, load, terminal, sensor, button, aux"
        )
    })
}

/// The values of the data fields of a module (`data`): name → text.
fn data_arg(
    args: &Map<String, Value>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let Some(value) = args.get("data").filter(|v| !v.is_null()) else {
        return Ok(Default::default());
    };
    let object = value
        .as_object()
        .ok_or("аргумент «data» — объект {поле: значение}")?;
    object
        .iter()
        .map(|(k, v)| {
            v.as_str()
                .map(|s| (k.clone(), s.to_owned()))
                .ok_or_else(|| format!("значение поля «{k}» — строка"))
        })
        .collect()
}

/// The fields in `data` must be fields of the element.
fn check_data(
    element: &crab_core::panel_element::ElementDef,
    data: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    for key in data.keys() {
        if !element.fields.iter().any(|f| f.name == *key) {
            let have: Vec<&str> = element.fields.iter().map(|f| f.name.as_str()).collect();
            return Err(format!(
                "у элемента «{}» нет поля «{key}»; есть: {}",
                element.id,
                if have.is_empty() {
                    "нет полей".to_owned()
                } else {
                    have.join(", ")
                }
            ));
        }
    }
    Ok(())
}

/// A module of the element `element`, not in the chain of the supply.
fn new_module(id: String, element: &str) -> Device {
    Device {
        id,
        kind: DeviceKind::Module,
        via: String::new(),
        no_pe: false,
        names: Vec::new(),
        main: false,
        element: element.to_owned(),
        data: Default::default(),
        rating: String::new(),
        part: String::new(),
        comment: String::new(),
        bind: String::new(),
        load: String::new(),
        poles: None,
        of: String::new(),
        form: ContactForm::default(),
        pins: String::new(),
        from: String::new(),
        free: true,
        series: String::new(),
        conductors: Vec::new(),
    }
}

/// Every element the model may use: the user's library, the built-in one and the copies kept in
/// the project (the first one with an id wins, in that order of the project, user, built-in).
fn all_elements(ctx: &dyn Context) -> Vec<crab_core::panel_element::ElementDef> {
    let user = ctx.library_dir();
    let builtin = user.parent().map(|p| p.join("library"));
    let mut found: Vec<crab_core::panel_element::ElementDef> = ctx.project().panel.elements.clone();
    for root in std::iter::once(user).chain(builtin) {
        for element in crab_core::panel_element::load_elements(&root).0 {
            if !found.iter().any(|e| e.id == element.id) {
                found.push(element);
            }
        }
    }
    found
}

fn find_element(ctx: &dyn Context, id: &str) -> Option<crab_core::panel_element::ElementDef> {
    all_elements(ctx).into_iter().find(|e| e.id == id)
}

fn pin_side_str(side: crab_core::panel_element::Side) -> &'static str {
    use crab_core::panel_element::Side;
    match side {
        Side::Top => "top",
        Side::Bottom => "bottom",
        Side::Left => "left",
        Side::Right => "right",
    }
}

fn pin_kind_str(kind: crab_core::panel_element::GroupKind) -> &'static str {
    use crab_core::panel_element::GroupKind;
    match kind {
        GroupKind::Plain => "common",
        GroupKind::Power => "power",
        GroupKind::Bus => "bus",
        GroupKind::Inputs => "inputs",
        GroupKind::Outputs => "outputs",
    }
}

fn elements_json(ctx: &dyn Context) -> Value {
    let user_dir = crab_core::panel_element::elements_dir(&ctx.library_dir());
    let list: Vec<Value> = all_elements(ctx)
        .iter()
        .map(|e| {
            let (cols, rows) = crab_core::panel_grid::size_of(e);
            let pins: Vec<Value> = crab_core::panel_grid::pins_of(e)
                .into_iter()
                .map(|p| {
                    json!({
                        "side": pin_side_str(p.side),
                        "cell": p.cell,
                        "kind": pin_kind_str(p.kind),
                        "name": p.name,
                        "caption": p.caption,
                    })
                })
                .collect();
            let svg_at = e.grid.svg_at.map(|r| {
                json!({
                    "x": r.x,
                    "y": r.y,
                    "w": r.w,
                    "h": r.h,
                    "angle": r.angle,
                })
            });
            let removable = user_dir
                .join(&e.id)
                .join(crab_core::panel_element::ELEMENT_FILE)
                .is_file();
            json!({
                "id": e.id,
                "name": e.name,
                "prefix": e.prefix,
                "fields": e.fields.iter().map(|f| json!({"name": f.name, "caption": f.caption})).collect::<Vec<_>>(),
                "groups": e.groups,
                "cols": cols,
                "rows": rows,
                "pins": pins,
                "svg": e.svg,
                "svg_at": svg_at,
                "frameless": e.grid.frameless,
                "power_phases": e.power_phases,
                "removable": removable,
            })
        })
        .collect();
    json!({"elements": list})
}

/// Checks one end of a hand wire: `device:terminal` of a device of the panel or of the board
/// (`A1:IO5`), or a supply line `bus:L1`.
fn check_end(panel: &Panel, end: &str) -> Result<(), String> {
    if let Some(line) = link_bus(end) {
        let mut lines: Vec<&str> = vec!["+24V", "0V"];
        lines.extend(panel.supply.lines());
        return if lines.contains(&line) {
            Ok(())
        } else {
            Err(format!(
                "в щите нет линии «{line}»; есть: {}",
                lines.join(", ")
            ))
        };
    }
    let well_formed = end
        .split_once(':')
        .is_some_and(|(device, terminal)| !device.is_empty() && !terminal.is_empty());
    if !well_formed {
        return Err(format!(
            "вывод «{end}»: нужен вид устройство:вывод, например K1:A2"
        ));
    }
    let device = link_device(end);
    if device != BOARD && panel.device(device).is_none() {
        return Err(format!("в щите нет устройства «{device}»"));
    }
    // A terminal of a device of the panel must be one the sheet draws; the board and its channels
    // are not checked here.
    if let (Some(d), Some((_, terminal))) = (panel.device(device), end.split_once(':')) {
        let terminals = crab_schematic::nets::terminals_of(panel, d);
        if !terminals.iter().any(|t| t == terminal) {
            return Err(format!(
                "у устройства «{device}» нет вывода «{terminal}»; есть: {}",
                terminals.join(", ")
            ));
        }
    }
    Ok(())
}

/// Sets the fields the arguments name.
fn apply(device: &mut Device, args: &Map<String, Value>) -> Result<(), String> {
    if let Some(v) = text(args, "rating")? {
        device.rating = v;
    }
    if let Some(v) = text(args, "part")? {
        device.part = v;
    }
    if let Some(v) = text(args, "comment")? {
        device.comment = v;
    }
    if let Some(v) = text(args, "bind")? {
        device.bind = v;
    }
    if let Some(v) = text(args, "load")? {
        device.load = v;
    }
    if let Some(v) = text(args, "of")? {
        device.of = v;
    }
    if let Some(v) = text(args, "from")? {
        device.from = v;
    }
    if let Some(v) = text(args, "form")? {
        device.form = match v.as_str() {
            "" | "no" => ContactForm::No,
            "nc" => ContactForm::Nc,
            "changeover" | "co" => ContactForm::Changeover,
            _ => return Err(
                "форма контакта: no (замыкающий), nc (размыкающий) или changeover (переключающий)"
                    .to_owned(),
            ),
        };
    }
    if let Some(v) = text(args, "series")? {
        // The circuit is one thing: the coil or an input of the board.
        if !v.is_empty() && text(args, "bind")?.is_none() {
            device.bind.clear();
        }
        device.series = v;
    }
    match args.get("poles") {
        None => {}
        Some(Value::Null) => device.poles = None,
        Some(v) => {
            device.poles = Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .filter(|n| (1..=4).contains(n))
                    .ok_or("аргумент «poles» — целое число от 1 до 4")?,
            );
        }
    }
    if let Some(v) = text(args, "via")? {
        device.via = v;
    }
    if args.contains_key("no_pe") {
        device.no_pe = flag(args, "no_pe")?;
    }
    if args.contains_key("main") {
        device.main = flag(args, "main")?;
    }
    Ok(())
}

/// Runs a panel command; `None` if `name` is not one.
pub fn call(ctx: &mut dyn Context, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if !NAMES.contains(&name) {
        return None;
    }
    let empty = Map::new();
    let args = args.as_object().unwrap_or(&empty);
    Some(run(ctx, name, args))
}

fn run(ctx: &mut dyn Context, name: &str, args: &Map<String, Value>) -> Result<Value, String> {
    let lib = ctx.library().clone();
    let id = text(args, "id")?.filter(|s| !s.is_empty());
    let need_id = || id.clone().ok_or_else(|| "нужен аргумент «id»".to_owned());
    match name {
        "get_panel" => Ok(read(ctx.project(), &lib)),
        "list_panel_elements" => Ok(elements_json(ctx)),
        "add_panel_module" => {
            let element = text(args, "element")?.ok_or("нужен аргумент «element»")?;
            let data = data_arg(args)?;
            let def = find_element(ctx, &element)
                .ok_or_else(|| format!("нет элемента «{element}»: смотрите list_panel_elements"))?;
            let mut added = String::new();
            ctx.edit(&mut |p| {
                let panel = &mut p.panel;
                let new = id
                    .clone()
                    .unwrap_or_else(|| panel.next_module_id(&def.prefix));
                if !crab_core::panel::is_valid_designation(&new) {
                    return Err(format!(
                        "недопустимое обозначение «{new}» (буквы, цифры, «_», «-» и «.», без пробелов)"
                    ));
                }
                if panel.device(&new).is_some() {
                    return Err(format!("обозначение «{new}» уже занято"));
                }
                check_data(&def, &data)?;
                if panel.element(&def.id).is_none() {
                    panel.elements.push(def.clone());
                }
                let mut device = new_module(new.clone(), &def.id);
                device.data = data.clone();
                panel.devices.push(device);
                added = new;
                Ok(())
            })?;
            Ok(json!({"id": added, "check": report(ctx.project(), &lib)}))
        }
        "add_panel_device" => {
            let kind = kind(&text(args, "kind")?.ok_or("нужен аргумент «kind»")?)?;
            let of = text(args, "of")?.unwrap_or_default();
            let mut added = String::new();
            ctx.edit(&mut |p| {
                let panel = &mut p.panel;
                if kind == DeviceKind::Aux && of.is_empty() {
                    return Err(
                        "у доп. контакта нужен аргумент «of» — аппарат, которому он принадлежит"
                            .to_owned(),
                    );
                }
                if kind == DeviceKind::Aux
                    && panel.device(&of).is_some_and(|d| d.kind == DeviceKind::Contactor)
                {
                    return Err(format!(
                        "-{of}: контактор — это контакты, доп. контакт привязывается к реле, модулю, автомату или УЗО"
                    ));
                }
                let new = match (&id, kind) {
                    (Some(id), _) => id.clone(),
                    (None, DeviceKind::Aux) => panel.next_aux_id(&of),
                    (None, _) => panel.next_id(kind),
                };
                if !crab_core::panel::is_valid_designation(&new) {
                    return Err(format!(
                        "недопустимое обозначение «{new}» (буквы, цифры, «_», «-» и «.», без пробелов)"
                    ));
                }
                if panel.device(&new).is_some() {
                    return Err(format!("обозначение «{new}» уже занято"));
                }
                if kind == DeviceKind::Relay && text(args, "load")?.is_some_and(|v| !v.is_empty()) {
                    return Err(format!(
                        "-{new}: катушка реле не питает другие устройства; подключите нагрузку к его контактам"
                    ));
                }
                let contactor = kind == DeviceKind::Contactor && !of.is_empty();
                let mut device = Device {
                    id: new.clone(),
                    kind,
                    via: String::new(),
                    no_pe: false,
                    names: Vec::new(),
                    main: false,
                    element: String::new(),
                    data: Default::default(),
                    rating: String::new(),
                    part: String::new(),
                    comment: String::new(),
                    bind: String::new(),
                    load: String::new(),
                    poles: None,
                    of: String::new(),
                    form: ContactForm::default(),
                    pins: String::new(),
                    from: String::new(),
                    free: false,
                    series: String::new(),
                    conductors: Vec::new(),
                };
                // A contactor's coil is bound after the device exists: bind_contacts renames it.
                let mut rest = args.clone();
                if contactor {
                    rest.remove("of");
                }
                apply(&mut device, &rest)?;
                panel.devices.push(device);
                added = if contactor {
                    crab_core::bind_contacts(p, &new, &of)?
                } else {
                    new
                };
                Ok(())
            })?;
            Ok(json!({"id": added, "check": report(ctx.project(), &lib)}))
        }
        "set_panel_device" => {
            let id = need_id()?;
            let new_kind = text(args, "kind")?.map(|k| kind(&k)).transpose()?;
            let new_id = text(args, "new_id")?.filter(|s| !s.is_empty());
            let data_set = data_arg(args)?;
            let mut done = id.clone();
            ctx.edit(&mut |p| {
                let kind_now = match new_kind {
                    Some(k) => k,
                    None => p
                        .panel
                        .device(&id)
                        .ok_or_else(|| format!("в щите нет устройства «{id}»"))?
                        .kind,
                };
                if kind_now == DeviceKind::Relay
                    && text(args, "load")?.is_some_and(|v| !v.is_empty())
                {
                    return Err(format!(
                        "-{id}: катушка реле не питает другие устройства; подключите нагрузку к его контактам"
                    ));
                }
                // A contactor's coil is bound by bind_contacts, below, once the rest is applied.
                let coil = if matches!(kind_now, DeviceKind::Contactor | DeviceKind::Aux)
                    && args.contains_key("of")
                {
                    Some(text(args, "of")?.unwrap_or_default())
                } else {
                    None
                };
                let mut rest = args.clone();
                if coil.is_some() {
                    rest.remove("of");
                }
                let panel = &mut p.panel;
                let device = panel
                    .devices
                    .iter_mut()
                    .find(|d| d.id == id)
                    .ok_or_else(|| format!("в щите нет устройства «{id}»"))?;
                if let Some(k) = new_kind {
                    device.kind = k;
                }
                apply(device, &rest)?;
                if args.contains_key("data") {
                    let (kind, element_id) = (device.kind, device.element.clone());
                    let element = panel.element(&element_id).cloned();
                    let device = panel
                        .devices
                        .iter_mut()
                        .find(|d| d.id == id)
                        .ok_or_else(|| format!("в щите нет устройства «{id}»"))?;
                    if kind != DeviceKind::Module {
                        return Err("поле data есть только у модуля".to_owned());
                    }
                    let element =
                        element.ok_or_else(|| format!("у модуля «{id}» нет элемента в проекте"))?;
                    check_data(&element, &data_set)?;
                    for (key, value) in &data_set {
                        if value.is_empty() {
                            device.data.remove(key);
                        } else {
                            device.data.insert(key.clone(), value.clone());
                        }
                    }
                }
                // One feed per panel: the main device takes the mark from the others (as the editor does).
                if panel.devices.iter().any(|d| d.id == id && d.main) {
                    for other in panel.devices.iter_mut().filter(|d| d.id != id) {
                        other.main = false;
                    }
                }
                // The contacts take the coil's id and number (<coil>.<n>); the rest follows the new id.
                let id = match coil {
                    Some(of) if kind_now == DeviceKind::Aux => crab_core::reassign_contact(p, &id, &of)?,
                    Some(coil) => crab_core::bind_contacts(p, &id, &coil)?,
                    None => id.clone(),
                };
                done = id.clone();
                // The manual layout of the sheets follows the new designation.
                if let Some(new) = &new_id {
                    crab_core::rename_device(p, &id, new)?;
                    done = new.clone();
                }
                Ok(())
            })?;
            Ok(json!({"ok": true, "id": done, "check": report(ctx.project(), &lib)}))
        }
        "reconnect_panel_device" => {
            let id = need_id()?;
            let fed_by = opt_text(args, "fed_by")?;
            let disconnected = args
                .get("disconnected")
                .map(|_| flag(args, "disconnected"))
                .transpose()?
                .unwrap_or(false);
            let branch_of = opt_text(args, "branch_of")?;
            let bind = opt_text(args, "bind")?;
            if disconnected
                && fed_by
                    .as_ref()
                    .is_some_and(|v| v.as_deref().is_some_and(|s| s != "?"))
            {
                return Err("нельзя одновременно задать disconnected и fed_by".to_owned());
            }
            let disconnect =
                disconnected || fed_by.as_ref().is_some_and(|v| v.as_deref() == Some("?"));
            if fed_by.is_none() && !disconnected && branch_of.is_none() && bind.is_none() {
                return Err("укажите fed_by, disconnected, branch_of или bind".to_owned());
            }
            // One edit: a refused step leaves the other links as they were.
            ctx.edit(&mut |p| {
                if p.panel.device(&id).is_none() {
                    return Err(format!("в щите нет устройства «{id}»"));
                }
                if disconnect {
                    let has_place = p.panel_layout.placed.contains_key(&id)
                        || p.panel_layout
                            .placed
                            .contains_key(&crab_core::part_key(&id, crab_core::COIL));
                    if !has_place {
                        let format = Format::from_code(&p.panel_layout.format).unwrap_or_default();
                        if let Ok((doc, _)) =
                            crab_schematic::build_document_unchecked_in(p, &lib, Lang::Ru, format)
                        {
                            let found = doc
                                .sheets
                                .iter()
                                .filter_map(|s| Some((s.id?, s)))
                                .find_map(|(sheet_id, s)| {
                                    s.items
                                        .iter()
                                        .filter_map(|item| match &item.kind {
                                            crab_schematic::ItemKind::Symbol {
                                                view,
                                                device,
                                                origin,
                                                ..
                                            } if device == &id => Some((*view == "power", *origin)),
                                            _ => None,
                                        })
                                        .max_by_key(|(is_power, _)| *is_power)
                                        .map(|(_, origin)| (sheet_id, origin))
                                });
                            if let Some((sheet_id, origin)) = found {
                                p.panel_layout.place(&id, sheet_id, origin.0, origin.1);
                            }
                        }
                    }
                    p.panel.disconnect_power(&id)?;
                } else if let Some(parent) = &fed_by {
                    p.panel.feed_from(&id, parent.as_deref())?;
                }
                if let Some(source) = &branch_of {
                    p.panel.branch_power(&id, source.as_deref())?;
                }
                if let Some(tag) = &bind {
                    rebind_device(p, &lib, &id, tag.as_deref())?;
                }
                Ok(())
            })?;
            Ok(json!({"ok": true, "check": report(ctx.project(), &lib)}))
        }
        "move_panel_symbol" => {
            let id = need_id()?;
            let view = text(args, "view")?
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "power".to_owned());
            if view != "power" && view != "control" {
                return Err("вид: power или control".to_owned());
            }
            let reset = flag(args, "reset")?;
            // Offsets are stored in units of 1/4 mm.
            let dx = millimetres(args, "dx_mm")? * 4.0;
            let dy = millimetres(args, "dy_mm")? * 4.0;
            let key = symbol_key(&view, &id);
            ctx.edit(&mut |p| {
                if p.panel.device(&id).is_none() {
                    return Err(format!("в щите нет устройства «{id}»"));
                }
                if reset {
                    p.panel_layout.clear_symbol(&key);
                } else {
                    p.panel_layout.set_shift(&key, dx, dy);
                }
                Ok(())
            })?;
            // The offset as stored, after snapping to the grid.
            let (sx, sy) = ctx.project().panel_layout.shift(&key);
            Ok(json!({"id": id, "view": view, "dx_mm": sx / 4.0, "dy_mm": sy / 4.0}))
        }
        "link_panel_terminals" => {
            let arg = |key: &str| -> Result<String, String> {
                text(args, key)?
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("нужен аргумент «{key}»"))
            };
            let from = arg("from")?;
            let to = arg("to")?;
            let remove = flag(args, "remove")?;
            let key = WireLink {
                from: from.clone(),
                to: to.clone(),
            }
            .key();
            ctx.edit(&mut |p| {
                let panel = &mut p.panel;
                // A wire has the same two ends in either order.
                let same =
                    |l: &WireLink| (l.from == from && l.to == to) || (l.from == to && l.to == from);
                if remove {
                    let before = panel.links.len();
                    panel.links.retain(|l| !same(l));
                    if panel.links.len() == before {
                        return Err(format!("провода «{key}» нет"));
                    }
                    return Ok(());
                }
                if from == to {
                    return Err("провод не может начинаться и кончаться на одном выводе".to_owned());
                }
                check_end(panel, &from)?;
                check_end(panel, &to)?;
                if link_bus(&from).is_some() && link_bus(&to).is_some() {
                    return Err("провод между двумя линиями не рисуется".to_owned());
                }
                if panel.links.iter().any(same) {
                    return Err(format!("провод «{key}» уже есть"));
                }
                panel.links.push(WireLink {
                    from: from.clone(),
                    to: to.clone(),
                });
                Ok(())
            })?;
            Ok(json!({"key": key, "check": report(ctx.project(), &lib)}))
        }
        "place_panel_device" => {
            let id = need_id()?;
            // A part key (`K1/coil`) belongs to its device.
            let device = split_part(&id).0.to_owned();
            let remove = flag(args, "remove")?;
            if remove {
                ctx.edit(&mut |p| {
                    if p.panel.device(&device).is_none() {
                        return Err(format!("в щите нет устройства «{device}»"));
                    }
                    p.panel_layout.unplace(&id);
                    Ok(())
                })?;
                return Ok(json!({"ok": true, "id": id}));
            }
            let sheet = text(args, "sheet")?
                .filter(|s| !s.is_empty())
                .ok_or("нужен аргумент «sheet»: power:N, control:N или free:N")?
                .parse::<SheetId>()?;
            if sheet.number() >= MAX_SHEETS {
                return Err(format!("лист «{sheet}»: номер листа меньше {MAX_SHEETS}"));
            }
            if !args.contains_key("x_mm") || !args.contains_key("y_mm") {
                return Err("нужны аргументы «x_mm» и «y_mm» — место на листе в мм".to_owned());
            }
            // Positions are stored in units of 1/4 mm.
            let x = millimetres(args, "x_mm")? * 4.0;
            let y = millimetres(args, "y_mm")? * 4.0;
            ctx.edit(&mut |p| {
                if p.panel.device(&device).is_none() {
                    return Err(format!("в щите нет устройства «{device}»"));
                }
                p.panel_layout.place(&id, sheet, x, y);
                Ok(())
            })?;
            // The place as stored, after snapping to the grid.
            let at = ctx.project().panel_layout.placed.get(&id).map(
                |p| json!({"sheet": p.sheet.to_string(), "x_mm": p.x / 4.0, "y_mm": p.y / 4.0}),
            );
            Ok(json!({"id": id, "placed": at}))
        }
        "set_panel_text" => set_text(ctx, args),
        "remove_panel_device" => {
            // A symbol of a part (`K1/coil`) removes the whole device, as in the editor.
            let raw = need_id()?;
            let id = crab_core::split_part(&raw).0.to_owned();
            ctx.edit(&mut |p| {
                if p.panel.device(&id).is_none() {
                    return Err(format!("в щите нет устройства «{id}»"));
                }
                p.panel.remove(&id);
                Ok(())
            })?;
            Ok(json!({"ok": true, "check": report(ctx.project(), &lib)}))
        }
        "set_panel_supply" => {
            let text = text(args, "supply")?.ok_or("нужен аргумент «supply»")?;
            let supply: Supply = serde_json::from_value(json!(text))
                .map_err(|_| "питание: dc24, ac230 или ac400".to_owned())?;
            ctx.edit(&mut |p| {
                p.panel.supply = supply;
                Ok(())
            })?;
            Ok(json!({"ok": true, "check": report(ctx.project(), &lib)}))
        }
        "set_panel_format" => {
            let text = text(args, "format")?.ok_or("нужен аргумент «format»")?;
            if Format::from_code(&text).is_none() {
                return Err("формат: a3 или a4".to_owned());
            }
            ctx.edit(&mut |p| {
                p.panel_layout.format = text.to_ascii_lowercase();
                Ok(())
            })?;
            Ok(json!({"ok": true, "check": report(ctx.project(), &lib)}))
        }
        "rename_panel_by_sheets" => {
            let lib = ctx.library().clone();
            let project = ctx.project();
            let format = Format::from_code(&project.panel_layout.format).unwrap_or_default();
            let (doc, _) =
                build_document_in(project, &lib, Lang::Ru, format).map_err(|e| e.to_string())?;
            let names = crab_schematic::sheet_designations(&doc, &project.panel);
            let count = names.len();
            ctx.edit(&mut |p| crab_core::rename_devices(p, &names))?;
            Ok(json!({"ok": true, "renamed": count, "check": report(ctx.project(), &lib)}))
        }
        "reset_panel_layout" => {
            ctx.edit(&mut |p| {
                p.panel_layout.clear_all();
                p.panel_layout.placed.clear();
                Ok(())
            })?;
            Ok(json!({"ok": true, "check": report(ctx.project(), &lib)}))
        }
        "save_panel_element" => {
            let name = text(args, "name")?.unwrap_or_default().trim().to_owned();
            if name.is_empty() {
                return Err("нужен аргумент «name»".to_owned());
            }
            let mut id = args
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            if id.is_empty() {
                let taken: Vec<String> = all_elements(ctx).into_iter().map(|e| e.id).collect();
                let base = crab_core::ident::ident_from_name(&name);
                id = base.clone();
                for n in 2.. {
                    if !taken.contains(&id) {
                        break;
                    }
                    id = format!("{base}_{n}");
                }
            }
            if !crab_core::ident::is_valid_ident(&id) {
                return Err(format!("id элемента «{id}» не годится"));
            }
            let prefix = text(args, "prefix")?
                .map(|s| s.trim().to_owned())
                .unwrap_or_else(|| "A".to_owned());
            let group = text(args, "group")?.unwrap_or_default();
            let svg = args
                .get("svg")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let frameless = args
                .get("frameless")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let power_phases = args
                .get("power_phases")
                .and_then(Value::as_u64)
                .filter(|&p| p > 0)
                .map(|p| p as u8);
            let svg_at = args.get("svg_at").and_then(|v| {
                if v.is_null() {
                    return None;
                }
                Some(crab_core::panel_element::SvgAt {
                    x: v.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    y: v.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    w: v.get("w").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                    h: v.get("h").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                    angle: v.get("angle").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                })
            });
            let mut def = crab_core::panel_element::ElementDef {
                id: id.clone(),
                name,
                prefix,
                group,
                svg,
                power_phases,
                ..Default::default()
            };
            if let Some(fields) = args.get("fields").and_then(Value::as_array) {
                for f in fields {
                    let name = f
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim();
                    if name.is_empty() {
                        continue;
                    }
                    def.fields.push(crab_core::panel_element::ElementField {
                        name: name.to_owned(),
                        caption: f
                            .get("caption")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_owned(),
                    });
                }
            }
            // The grid of terminals: sides, cells, kinds and names of the pins.
            let cols = args.get("cols").and_then(Value::as_u64).unwrap_or(6) as u16;
            let rows = args.get("rows").and_then(Value::as_u64).unwrap_or(4) as u16;
            let mut pins: Vec<crab_core::panel_grid::GridPin> = Vec::new();
            if let Some(list) = args.get("pins").and_then(Value::as_array) {
                for p in list {
                    let side = match p.get("side").and_then(Value::as_str).unwrap_or("top") {
                        "left" => crab_core::panel_element::Side::Left,
                        "right" => crab_core::panel_element::Side::Right,
                        "bottom" => crab_core::panel_element::Side::Bottom,
                        _ => crab_core::panel_element::Side::Top,
                    };
                    let kind = match p.get("kind").and_then(Value::as_str).unwrap_or("common") {
                        "power" => crab_core::panel_element::GroupKind::Power,
                        "bus" => crab_core::panel_element::GroupKind::Bus,
                        "inputs" => crab_core::panel_element::GroupKind::Inputs,
                        "outputs" => crab_core::panel_element::GroupKind::Outputs,
                        _ => crab_core::panel_element::GroupKind::Plain,
                    };
                    pins.push(crab_core::panel_grid::GridPin {
                        side,
                        cell: p.get("cell").and_then(Value::as_u64).unwrap_or(0) as u16,
                        kind,
                        name: p
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_owned(),
                        caption: p
                            .get("caption")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_owned(),
                    });
                }
            }
            crab_core::panel_grid::apply(&mut def, cols, rows, &pins);
            def.grid.svg_at = svg_at.filter(|_| !def.svg.is_empty());
            def.grid.frameless = frameless;
            def.validate()?;
            let svg_notes = if !def.svg.is_empty() {
                crab_schematic::check_svg(&def.svg)?
            } else {
                Vec::new()
            };
            let root = ctx.library_dir();
            let dir = crab_core::panel_element::elements_dir(&root).join(&id);
            def.write(&dir).map_err(|e| e.to_string())?;
            if ctx.project().panel.elements.iter().any(|e| e.id == def.id) {
                let copy_def = def.clone();
                ctx.edit(&mut |p| {
                    if let Some(copy) = p.panel.elements.iter_mut().find(|e| e.id == copy_def.id) {
                        *copy = copy_def.clone();
                    }
                    Ok(())
                })?;
            }
            Ok(json!({"ok": true, "id": id, "svg_notes": svg_notes}))
        }
        "remove_panel_element" => {
            let id = need_id()?;
            if !crab_core::ident::is_valid_ident(&id) {
                return Err(format!("id элемента «{id}» не годится"));
            }
            let root = ctx.library_dir();
            let dir = crab_core::panel_element::elements_dir(&root).join(&id);
            if !dir.join(crab_core::panel_element::ELEMENT_FILE).is_file() {
                return Err(format!("нет своего элемента «{id}»"));
            }
            // Into the trash, not deleted: the user can get the element back by hand.
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let trash = root.join(".trash");
            std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
            let to = trash.join(format!("{id}-{stamp}"));
            std::fs::rename(&dir, &to).map_err(|e| e.to_string())?;
            Ok(json!({"ok": true, "trash": to.display().to_string()}))
        }
        "build_panel" => build(ctx, &lib, args),
        _ => unreachable!("checked by NAMES"),
    }
}

fn build(ctx: &mut dyn Context, lib: &Library, args: &Map<String, Value>) -> Result<Value, String> {
    let lang = match text(args, "lang")?.as_deref() {
        None | Some("") => Lang::Ru,
        Some(code) => Lang::from_code(code).ok_or("язык: ru или en")?,
    };
    let format = match text(args, "format")?.as_deref() {
        None | Some("") => Format::A3,
        Some(code) => Format::from_code(code).ok_or("формат: a3 или a4")?,
    };
    if ctx.project().panel.devices.is_empty() {
        return Err("щит пуст: сначала добавьте устройства (add_panel_device)".to_owned());
    }
    let (doc, nets) =
        build_document_in(ctx.project(), lib, lang, format).map_err(|e| e.to_string())?;
    // The numbers of the wires stay the same at the next build.
    if nets.wire_numbers() != ctx.project().panel.wire_numbers {
        ctx.edit(&mut |p| {
            nets.store(&mut p.panel);
            Ok(())
        })?;
    }
    let p = ctx.project();
    let folder = p.path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let out = match text(args, "out")?.filter(|s| !s.is_empty()) {
        Some(name) => folder.join(pdf_name(&name)?),
        None => folder.join(format!("{}_panel.pdf", p.display_name())),
    };
    let pdf = crab_pdf::compile(crab_schematic::doc::typst_source(&doc, lang))
        .map_err(|e| e.to_string())?;
    std::fs::write(&out, pdf).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(json!({
        "file": out.display().to_string(),
        "sheets": doc.sheets.len(),
        "wires": nets.wires.len(),
        "check": report(ctx.project(), lib),
    }))
}

/// `out` of `build_panel`: only a file name in the project folder, `.pdf` added when missing.
fn pdf_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return Err(format!(
            "«{name}»: укажите только имя файла, без папок; PDF ляжет рядом с проектом"
        ));
    }
    Ok(if name.to_ascii_lowercase().ends_with(".pdf") {
        name.to_owned()
    } else {
        format!("{name}.pdf")
    })
}

/// `set_panel_text`: a new free text, a change of one, or its removal.
fn set_text(ctx: &mut dyn Context, args: &Map<String, Value>) -> Result<Value, String> {
    let id = match args.get("text_id") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("аргумент «text_id» — номер надписи из get_panel")?,
        ),
    };
    let known = |p: &Project, id: u32| {
        p.panel_layout
            .text(id)
            .map(|_| ())
            .ok_or_else(|| format!("на листах нет надписи {id}"))
    };
    if flag(args, "remove")? {
        let id = id.ok_or("для удаления нужен «text_id» надписи")?;
        ctx.edit(&mut |p| {
            known(p, id)?;
            p.panel_layout.remove_text(id);
            Ok(())
        })?;
        return Ok(json!({"ok": true, "text_id": id}));
    }
    let sheet = text(args, "sheet")?
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<SheetId>())
        .transpose()?;
    if let Some(sheet) = sheet.filter(|s| s.number() >= MAX_SHEETS) {
        return Err(format!("лист «{sheet}»: номер листа меньше {MAX_SHEETS}"));
    }
    let place = match (args.contains_key("x_mm"), args.contains_key("y_mm")) {
        (true, true) => Some((
            millimetres(args, "x_mm")? * 4.0,
            millimetres(args, "y_mm")? * 4.0,
        )),
        (false, false) => None,
        _ => return Err("«x_mm» и «y_mm» задаются вместе".to_owned()),
    };
    let body = match args.get("text") {
        None => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("аргумент «text» должен быть строкой".to_owned()),
    };
    let size = match args.get("size") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|x| (6.0..=60.0).contains(x))
                .ok_or("аргумент «size» — число от 6 до 60")? as f32,
        ),
    };
    let bold = match args.get("bold") {
        None => None,
        Some(_) => Some(flag(args, "bold")?),
    };
    let mut made = id;
    ctx.edit(&mut |p| {
        let layout = &mut p.panel_layout;
        let id = match id {
            Some(id) => {
                known(p, id)?;
                id
            }
            None => {
                let sheet = sheet
                    .ok_or("для новой надписи нужен «sheet»: power:N, control:N или free:N")?;
                let (x, y) = place.ok_or("для новой надписи нужны «x_mm» и «y_mm»")?;
                let body = body.as_deref().ok_or("для новой надписи нужен «text»")?;
                layout
                    .add_text(sheet, x, y, body)
                    .ok_or("слишком много надписей на листах щита")?
            }
        };
        let layout = &mut p.panel_layout;
        let Some(t) = layout.texts.iter_mut().find(|t| t.id == id) else {
            return Err(format!("на листах нет надписи {id}"));
        };
        if let Some(sheet) = sheet {
            t.sheet = sheet;
        }
        if let Some((x, y)) = place {
            // The place is absolute: the offset by hand is dropped.
            t.x = x;
            t.y = y;
        }
        let (text, size, bold) = (
            body.clone().unwrap_or_else(|| t.text.clone()),
            size.unwrap_or(t.size),
            bold.unwrap_or(t.bold),
        );
        if place.is_some() {
            layout.symbols.remove(&crab_core::text_key(id));
        }
        layout.set_text(id, &text, size, bold);
        made = Some(id);
        Ok(())
    })?;
    let id = made.ok_or("надпись не создана")?;
    let shown = texts(ctx.project())
        .into_iter()
        .find(|t| t["text_id"] == json!(id));
    Ok(json!({"text_id": id, "text": shown}))
}

#[cfg(test)]
mod tests {
    use super::pdf_name;

    #[test]
    fn pdf_goes_only_to_the_project_folder() {
        assert_eq!(pdf_name("щит").unwrap(), "щит.pdf");
        assert_eq!(pdf_name("щит.PDF").unwrap(), "щит.PDF");
        for bad in [
            "../x.pdf",
            "..",
            r"C:\x.pdf",
            r"\\host\share\x",
            "/etc/x",
            "a/b.pdf",
            "",
            ".pdf",
        ] {
            assert!(pdf_name(bad).is_err(), "{bad}");
        }
    }
}
