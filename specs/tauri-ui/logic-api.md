# Контракт холста логики (этап 2)

Команды Tauri (`crates/crab-tauri`), ответы JSON, ошибки — строка на русском.
Правки — только через `run_command(name, args)` (общий набор команд `crab-ai`).

## `logic_view()` → `LogicView`

```json
{
  "sheets": [{ "number": 1, "title": "Насос" }],
  "blocks": [{
    "id": "pump", "kind": "digital_out", "label": "DO", "group": "Входы и выходы",
    "shape": "box",            // "box" | "get" (чтение переменной) | "set" (запись переменной)
    "sheet": 1, "x": 420, "y": 60, "w": 120, "h": 70,
    "inputs":  [{ "name": "in", "label": "in", "ty": "bool", "inverted": false, "value": null }],
    "outputs": [{ "name": "q",  "label": "Q",  "ty": "bool", "inverted": false }],
    "note": "GPIO5",           // короткая строка под блоком или null
    "tag": "pump"              // id тега, который показывает блок (сам тег или его копия), или null
  }],
  "links": [{ "from": "level_low.q", "to": "pump.in", "ty": "bool" }]
}
```

- Координаты и размеры — в тех же единицах, что у egui-редактора (`layout.toml`, сетка 10).
  Размер считается как `canvas/geometry.rs::size`: шапка 20, строка порта 20, +10 снизу,
  ширина по тексту (≈ 0,58 × кегль на символ), кратна 10, не меньше 64; у `get`/`set` — высота 20
  (у `set` с входом En — 40).
- Порт `i` стоит на высоте `20 + 20 × (i + 0,5)` от верха блока; входы слева, выходы справа.
  У `get`/`set` — по центру боковой стороны.
- `ty` порта: `bool | int | float | string | any | number | same`. `ty` связи — тип выхода-источника;
  если он `any/number/same` — тип входа; иначе `any`.
- `value` входа — константа на входе текстом (`"true"`, `"5"`, `"5s"`) или `null`.
- `label` блока: символ блока (`&`, `≥1`, `TON`) или его название; у `get`/`set` — имя переменной.
- Блоки без позиции в `layout` (виджеты веб-страницы) в ответ не входят.

## `block_info(id)` → свойства блока

```json
{
  "id": "t1", "kind": "timer_on", "name": "Таймер с задержкой включения", "description": "…",
  "params": [{
    "name": "time", "label": "Время", "kind": "duration", "value": "5s", "default": "5s",
    "min": null, "max": null, "choices": [], "description": "…", "as_input": false
  }]
}
```

- `kind` параметра — как в `block.toml` (serde-имя `ParamKind`); `value` — текущее значение
  (явное или по умолчанию) тем же JSON, что принимает `set_params`.
- `choices`: `[{ "value": …, "label": "…" }]` для выбора из списка.

## Правки мышью (через `run_command`)

| Действие | Команда |
|---|---|
| перенос блока | `move_block {id, x, y, sheet}` |
| связь | `connect {from: "a.q", to: "b.in"}` |
| удалить связь | `disconnect {to}` |
| удалить блок | `remove_block {id}` |
| бросок из библиотеки | `add_block {type, sheet, x, y}` |
| параметр | `set_params {id, params: {name: value}}` |
| библиотека | `list_block_types {}` → `[{type, name, group, description}]` |

После каждой правки фронтенд заново читает `logic_view`, `status`, `project_tree`.

## Теги и переменные (задача 8)

Новые команды общего набора (`crab-ai`, их получает и ИИ):

| Команда | Что делает |
|---|---|
| `delete_from_sheet {id}` | как Delete в egui-редакторе: сервис (Wi-Fi, MQTT…) и тег (вход/выход с выводом) уходят с листа, но остаются в проекте; копия тега удаляется; прочие блоки удаляются |
| `place_on_sheet {id, sheet, x, y}` | как бросок из дерева в egui: тег, уже стоящий на листе, получает копию; иначе блок ставится (или переносится) в точку. Ответ `{id}` — id поставленного блока |
| `remove_tag {id}` | убрать тег из проекта вместе со всеми копиями |
| `add_variable_block {var, write, sheet, x?, y?}` | как раньше, плюс необязательная точка |

`project_tree` дополняется:

- `inputs[]`, `outputs[]`: `placed: bool` (тег или его копия стоит на листе), `ty` — тип главного порта
  (`bool | int | float | string | any`).
- `variables[]`: `used: bool` (есть блоки чтения/записи или привязки), `init` (JSON или null), `retain: bool`.

Холст: Delete на блоке → `delete_from_sheet` (вместо `remove_block`).

## Проверка, сборка, заливка (задача 9)

Команды Tauri (`crab-tauri`):

| Команда | Ответ |
|---|---|
| `check_project()` | `{errors: [{text, block?: string, sheet?: number}], warnings: [...], order?: [...]}` — ответ команды `check` общего набора, как есть |
| `build_modules()` | ответ команды `build` общего набора (`[{sheet, name, size…}]`) |
| `list_ports()` | `[{name: "COM5", label: "COM5 — USB-SERIAL CH340"}]` |
| `upload(port: string \| null, debug: bool)` | сразу `{}`; работа в фоне, ход — события `job` |
| `flash_master(port: string \| null)` | сразу `{}`; работа в фоне, ход — события `job` |

Событие Tauri `job`: `{kind: "upload" | "flash", state: "running" | "ok" | "error", text: string}` —
несколько `running` с ходом, в конце одно `ok` или `error`. Пока идёт работа, второй запуск даёт ошибку
«Уже идёт заливка».

`port = null` — как в egui-редакторе: порт или адрес из настроек платы проекта, иначе единственный USB-порт.

## Конструкторы экранов и веб-интерфейса (встроены)

Страницы `crab-web` (`/screens`, `/designer`, `/common.js`, `/common.css`, `/dispfont.js`, `/ui_page.html`)
отдаёт сам Tauri по своей схеме `crab://` (в окне это `http://crab.localhost/…` на Windows и
`crab://localhost/…` на Linux/Android). `POST /api/<команда>` этой схемы идёт в тот же `AppState.run`, что
и холст: общая отмена, общий признак «изменено». После правки со страницы Tauri шлёт событие
`project-changed`, фронтенд перечитывает вид.

Фронтенд показывает страницу во `<iframe>` в центре, пункты полосы слева «Экраны» и «Веб». Вне Tauri
(браузер, заглушки) — `http://127.0.0.1:8080/…` (запущенный `crablogic-web`) с подсказкой, если не отвечает.
