# Контракт листов щита (этап 3, задача 10)

Команды Tauri (`crates/crab-tauri`), JSON, ошибки — строка на русском.
Единицы — четверть миллиметра, y вниз, от левого верхнего угла страницы (как `crab_schematic::Op`).

## `panel_sheets()` → список листов документа

```json
{ "format": "A3", "lang": "ru", "page": { "w": 1680, "h": 1184 },
  "sheets": [{ "index": 0, "title": "Титульный лист", "kind": "title", "sheet_id": null },
             { "index": 1, "title": "Силовая схема", "kind": "power", "id": "P1", "sheet_id": "power:0" }],
  "errors": 0 }
```

- `kind`: `title | power | control | free | table` (по `SheetId` и месту листа; титул и таблицы — без `id`).
- `sheet_id` — лист так, как его называют команды (`power:0`, `control:1`, `free:2`; `null` у титула и таблиц);
  `id` — короткое обозначение (`P1`) для людей.
- `format` и `lang` — те, что выбраны в свойствах схемы щита egui-редактора (найти, где они хранятся:
  `panelview/canvas.rs::sheet_settings`); `errors` — число ошибок `check_panel`.

## `panel_sheet(index)` → один лист

```json
{ "index": 1, "title": "Силовая схема", "page": { "w": 1680, "h": 1184 },
  "frame": [Op…], "ops": [Op…],
  "items": [{ "kind": "symbol", "device": "K1", "view": "power", "ops": [3, 4, 5], "bbox": [x, y, w, h] },
            { "kind": "wire", "key": "K1:2>M1:L1", "ops": [9], "bbox": [...] },
            { "kind": "label", "key": "label:…", "ops": [12], "bbox": [...] },
            { "kind": "bus", "ops": [...], "bbox": [...] }, { "kind": "line_row", "device": "W1", "ops": [...], "bbox": [...] }] }
```

`Op` (поле `op` — вид):

| op | поля |
|---|---|
| `line` | `points: [[x,y]…]`, `width`, `dashed`, `rgb: "#202020"` |
| `rect` | `x, y, w, h, width, rgb` |
| `circle` | `x, y, r, width, rgb` |
| `dot` | `x, y, r, rgb` |
| `text` | `x, y, text, size, align: "left"|"center"|"right", bold, vertical, rgb` |

- Текст: `y` — середина строки; `x` — левый край, середина или правый край по `align`; `vertical` —
  повёрнут на 90° против часовой, `x` — его средняя линия. `size` — кегль шрифта (ГОСТ тип Б).
- `bbox` пункта — охват его операций (текст — по ширине ≈ 0,5 × size на символ).
- Лист рисуется на белой бумаге в любой теме (как PDF).

# Правка щита мышью (задачи 11–12, первый заход)

Попадание и бросок считаются в Rust (`crab_schematic::hit`, `crab_schematic::edit`), их же
использует egui-редактор. Координаты — четверть мм страницы (как у `Op`); команды общего набора
(`crab-ai`) — в мм (делить на 4).

## `panel_hit(index, x, y, tol)` → что под точкой (или `null`)

Порядок — как при нажатии мыши: сначала ссылка (`ref`), затем то, что тянут (`port`, `bend`, `jog`,
`text`, `bus`, `line_row`, `symbol`), затем конец шины и провод. Нажатие берётся с зажатым Shift
(текст и таблица контактов катушки двигаются нажатием), Ctrl не передаётся. Варианты (`what`):

| what | поля | перетаскивание → команда |
|---|---|---|
| `port` | `device, port, x, y` | к другому `port` → `link_panel_terminals {from: "K1:A1", to: "M1:L1"}` |
| `bend` | `key, y` | `panel_layout_edit {edit: {kind: "bend", key, y}}` (y — новое положение) |
| `jog` | `key, start, both, x` | `panel_layout_edit {edit: {kind: "jog", key, start, both, x}}` |
| `label` | `key` | `panel_layout_edit {edit: {kind: "move", key, dx, dy}}` (сдвиг за жест) |
| `text` | `id` | `set_panel_text {text_id, x_mm, y_mm}` |
| `symbol` | `device, view, key` | `panel_layout_edit {edit: {kind: "move", key, dx, dy}}` |
| `bus` | `index, k, key` | `panel_layout_edit {edit: {kind: "move", key, dx, dy}}` (линия питания — только вверх и вниз) |
| `line_row` | `device, key` | `panel_layout_edit {edit: {kind: "move", key, dx, dy}}` (ряды и стояк — по своей оси) |
| `wire` | `key` | — (выбор) |
| `bus_end` | `index, k, to` | — (выбор; `to` — лист, на который линия идёт дальше, с 1) |
| `ref` | `sheet, zone` | — щелчок открывает лист `sheet` (с 0) и зону `zone` |

`panel_layout_edit {edit: {kind: "reset", key}}` — вернуть провод или изображение на авто-место.
Все правки идут через `AppState.edit` (общая отмена, одна правка — один шаг).

## `panel_palette()` → палитра

```json
[{ "group": "Защита", "items": [{ "id": "breaker/whole", "name": "Автомат",
   "preview": { "x": -30, "y": -40, "w": 60, "h": 80, "ops": [Op…] } }] }]
```
Группы и их порядок — как в палитре «Элементы» egui (`crab_schematic::edit::palette`): виды устройств по
частям (`breaker/whole`, `relay/coil`, `relay/contact`, `contactor/whole`) и модули (`module/<id элемента>`).
`preview` — картинка вокруг начала координат: `x, y` — левый верхний угол её рамки, `w, h` — размер.

## `panel_drop {palette_id, index, x, y}` → `{id}` нового устройства

Как бросок из палитры в egui (`edit::drop_palette`): устройство создаётся и ставится на лист `index` в точку.
Линия питания (`line`) не ставится на лист: она добавляется к аппарату под точкой.

## Удаление и прочее

- устройство → `remove_panel_device {id}`; надпись → `set_panel_text {text_id, remove: true}`;
  провод → `panel_delete_wire {key}` (ручной провод удаляется, автоматический — вырезается, как в egui).
- Свойства устройства: `get_panel` (поля устройства) и `set_panel_device {id, …}`; новая надпись —
  `set_panel_text {sheet: "power:0", x_mm, y_mm, text}` (лист — `id` листа из `panel_sheets`).
- PDF: `build_panel {format, lang}` через `run_command`.
