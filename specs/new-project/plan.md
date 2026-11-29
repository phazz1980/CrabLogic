# План: окно «Новый проект»

## Rust (`crates/crab-tauri`)

`src/newproject.rs`, команды Tauri:

- `new_project_options()` →
  ```json
  { "folder": "C:/Users/…/Documents/CrabLogic",
    "default_name": "Проект 28.11",
    "controllers": [{ "fqbn": "esp32:esp32:esp32", "name": "ESP32", "hint": "…", "main": true }],
    "boards": [{ "id": "esp32c3_supermini", "name": "ESP32-C3 Super Mini", "fqbn": "…", "user": false }],
    "examples": [{ "id": "pump", "name": "Насос", "description": "…" }] }
  ```
  Контроллеры — список `crab-editor/src/boardcfg.rs` (те же fqbn и названия); `main` у ESP32, C3, S3.
  Платы — `crab_core::pins::BOARD_MODELS` и `library.boards()`; как плата записывается в проект —
  как в egui (`boardcfg.rs`, `boardedit.rs`). Примеры — папки `examples/*` с `project.toml`
  (имя и описание из него), ищутся как `library` (рядом с программой или выше по папкам).
- `create_project(args)` с `{name?, folder?, fqbn, board?, example?, description?, host?, password?, on_exists?}`:
  `on_exists`: отсутствует → при занятом файле ошибка-ответ `{"exists": true, "path", "suggested": "Насос 28.11"}`
  (не исключение); `"open"` — открыть существующий; `"suggested"` — создать под предложенным именем.
  Успех — `Status` открытого проекта (как `open_project`).
- Пустой проект собирается как `create_project` в `crab-editor/src/app/project.rs`, сохраняется
  `crab_pdf::save_project`. Пример: загрузить папку примера, поменять путь/имя/плату/описание/связь, сохранить
  как `.crab` (оригинал не трогать).
- Папка проектов — копия `theme::default_projects_dir` (egui-крейт не подключаем).

## Фронтенд (`ui/`)

`components/NewProjectDialog.tsx` + `api.newProjectOptions()`, `api.createProject()` (заглушки в браузере).
Карточки контроллеров (главные три крупно, «Другие» — список), выбор платы, примеры, описание,
переключатель USB/сеть с полями, папка (в Tauri — `@tauri-apps/plugin-dialog` нет; пока поле текста).
Вопрос о совпадении имени — второй шаг того же окна. Пункт меню и Ctrl+N.

## Риски

Список контроллеров живёт в egui-крейте — копия в `crab-tauri`; позже вынести в `crab-core`.
