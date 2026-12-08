# План: визитка и веб-демо редактора Tauri на VPS

## Архитектура крейтов

```
crates/crab-app/      ядро редактора без Tauri: AppState, EditLock, view, panel, boards,
                      buses, diag, libview, network, newproject, settings (без winreg),
                      scheme (маршрутизатор crab-web без tauri::http), sim (с колбэком)
crates/crab-tauri/    тонкая оболочка Tauri поверх crab-app (+ debug, jobs, monitor,
                      netfind, preview, recent, stats, update, watch, winreg)
crates/crab-server/   HTTP + WebSocket сервер (axum + tokio) для VPS-демо:
                      статика визитки (/) и ui/dist (/demo/), гостевые сессии в памяти,
                      /demo/api/cmd/{name}, /demo/api/*, /demo/ws, маршруты crab-web
```

Границы: `crab-core`, `crab-codegen`, `crab-sim`, `crab-schematic`, `crab-layout`, `crab-web` не меняются (или минимально). `crab-app` не зависит от `tauri`, `rfd`, `serialport`, `winreg`, `ureq`.

## Сервер `crates/crab-server`

- **Сессии:** cookie `crab_demo_session` (`HttpOnly; SameSite=Lax; Path=/`, 128-бит случайный hex). При первом запросе создаётся новая сессия с загруженным примером `pump` и общей `Arc<Library>` (чтобы библиотека не дублировалась в памяти на каждую сессию — экономия ОЗУ на 1 ГБ VPS!).
- **Хранение сессий:** `SessionStore` с `Mutex<HashMap<String, Arc<Session>>>`:
  - `Session`: `state: Mutex<AppState>`, `sim: Mutex<Option<SimHandle>>`, `events: broadcast::Sender<WsEvent>`, `last_active: Mutex<Instant>`.
  - Фоновая задача раз в 60 с удаляет сессии, неактивные дольше `CRAB_SESSION_TTL_SECS` (по умолчанию 1200 с), при удалении дропает `SimHandle` (останавливая поток симуляции).
  - При превышении `CRAB_MAX_SESSIONS` (по умолчанию 64) вытесняется самая старая неактивная сессия.
  - Глобальный счётчик активных симуляций (`AtomicUsize`, лимит `CRAB_MAX_SIMS = 10`): 11-я одновременная симуляция получает понятное сообщение «Сейчас заняты все слоты симуляции, попробуйте через минуту».
- **Маршруты:**
  - `GET /` и `/img/*` — визитка (`docs/`).
  - `GET /demo` → редирект на `/demo/`; `GET /demo/` и `/demo/assets/*` — собранный `ui/dist/` с внедрением `<script>window.__CRAB_SERVER_MODE__=true;</script>` (или мета-тега) в `/demo/index.html`, чтобы один и тот же `ui/dist` работал и в Tauri, и на сервере!
  - `POST /demo/api/cmd/{name}` — выполняет команду `crab-app` для сессии из cookie (JSON аргументы → JSON ответ; ошибка — HTTP 400 с `{ "error": "..." }`).
  - `GET /demo/api/examples` — список примеров из `examples/`.
  - `POST /demo/api/open-example` — загружает выбранный пример (останавливая симуляцию) и возвращает `Status`.
  - `POST /demo/api/upload-project` — принимает тело `.crab` (до 2 МБ) и заголовок/query `name`, загружает в память через `Project::from_archive_bytes`, возвращает `Status`.
  - `GET /demo/api/download-project` — упаковывает текущий проект сессии через `Project::archive_bytes(&[])` и отдаёт `application/octet-stream` с `Content-Disposition: attachment`.
  - `GET /demo/ws` — WebSocket сессии, пересылает события `{"event":"sim","payload":...}` и `{"event":"project-changed","payload":null}`.
  - `GET /designer`, `/screens`, `/common.js`, `/dispfont.js`, `/common.css`, `/ui_page.html`, `/ping` и `POST /api/{cmd}` — конструкторы `crab-web` через `crab_app::scheme::route`, с отправкой `project-changed` в WS при изменении проекта.
- **Песочница:** команды записи на диск (`save_project`, `save_project_as`, `user_library_edit`, `board_save`, `board_delete`, `save_editor_settings`, `register_file_assoc`) и железные команды (`upload`, `flash_master`, `pull_project`, `list_ports`, `debug_*`, `monitor_*`, `find_boards`, `write_net_key`) не трогают сервер и возвращают безопасные ответы/пояснения. `create_project` создаёт проект только в памяти сессии (без записи на диск).

## Фронтенд (`ui-shared` + `ui`)

- `ui/vite.config.ts`: `base: "./"` — относительные пути к ассетам работают одинаково и в Tauri, и под `/demo/`.
- `ui-shared/src/api.ts`:
  - `isServer(): boolean` — проверяет флаг `window.__CRAB_SERVER_MODE__ === true`.
  - Единый хелпер `callBackend<T>(cmd, args)` (если `isTauri()` → `invoke`, если `isServer()` → `fetch("/demo/api/cmd/" + cmd, { method: "POST", ... })`).
  - WebSocket-клиент `/demo/ws` с автопереподключением и подписками `sim` и `project-changed`.
  - Новые функции для демо: `openDemoExample(id)`, `uploadDemoProject(file)`, `downloadDemoProject()`.
- `ui-shared/src/webbase.ts`: в режиме `isServer()` возвращает `""` (корень того же домена: `/designer`, `/screens`).
- `ui/src/App.tsx`, `AppBar.tsx`, `NewProjectDialog.tsx`:
  - В режиме `isServer()`:
    - При старте не требуется путь на диске — сервер сразу отдаёт статус открытого примера `pump`.
    - «Открыть…» открывает браузерный выбор `.crab` файла (`<input type="file" accept=".crab">`) и грузит на сервер.
    - «Сохранить» (`Ctrl+S`) скачивает текущий проект как `.crab` на ПК пользователя.
    - Меню «Примеры» открывает выбранный пример в сессии через `openDemoExample(id)`.
    - В шапке: бейдж «Демо», кнопка скачивания `.crab`, ссылка «О программе / Скачать» (`/`). Скрыты/отключены `PortPicker`, кнопки заливки/прошивки/отладки/монитора, `UpdateNotice`, запрос телеметрии.

## Визитка (`docs/index.html`)

- Обновить версию с `2.0.0` на `2.7.3` во всех 6 языках (`ru`, `en`, `es`, `zh`, `hi`, `bn`).
- Отразить актуальные возможности (редактор Tauri, электрический щит, ESP32 / ESP32-C3 / ESP32-S3, веб-конструктор, экраны, симуляция, интерактивное демо в браузере на `/demo/`).

## Развёртывание на Ubuntu VPS (1 ГБ ОЗУ, 10 ГБ диск)

- `deploy/Caddyfile` — авто-HTTPS по домену, сжатие `encode zstd gzip`, `reverse_proxy 127.0.0.1:8090`.
- `deploy/crablogic-demo.service` — systemd-юнит под отдельным пользователем `crablogic`, `MemoryHigh=550M`, `MemoryMax=700M`, лимиты сессий через env.
- `deploy/install-ubuntu.sh` и `deploy/README.md` — установка Caddy + распаковка архива + запуск сервиса.
- `.github/workflows/demo-server.yml` — сборка Linux x86_64 release-бинаря `crablogic-server` и `ui/dist`, упаковка в `crablogic-demo-linux-x86_64.tar.gz`.

## Риски

- **Память на 1 ГБ VPS:** `AppState` не должен клонировать полную библиотеку на каждую сессию без нужды — проверяем размер и при возможности делим `Arc<Library>` (или загружаем один раз в `SessionStore`, а в `AppState` храним/клонируем эффективно; с `CRAB_MAX_SESSIONS=64` и TTL 20 мин пик памяти держится < 250–350 МБ).
- **Одновременная компиляция WASM / симуляция:** ограничиваем число одновременных симуляций (`CRAB_MAX_SIMS=10`) и запускаем `sim_start` / `build_modules` в `spawn_blocking`.
- **Незакоммиченные правки в рабочей копии (`net-key`):** не откатываем и не ломаем существующие изменения в `crab-tauri` и `ui/` — аккуратно переносим их вместе с кодом в `crab-app`.
