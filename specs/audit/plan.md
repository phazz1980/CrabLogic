# План аудита CrabLogic (Ponytail)

Дата: 2026-12-07. Egui (`crab-editor`, `crab-demo`) исключён: будет удалён.
Аудит идёт в режиме «только отчёт»; отчёты кладём в `specs/audit/<номер>-<секция>.md`.

## Подготовка

- [ ] Закоммитить текущее состояние, создать ветку `audit`.
- [ ] Решить, что остаётся из `ui/` (React) и `ui-solid`; второй не аудитим.
- [ ] Исключить из аудита: `node_modules`, `target`, `.git`, `docs/demo`, `bench`, `examples`, `specs`.

## Шаги

| # | Секция | Что входит | Модель |
|---|---|---|---|
| 1 | Ядро прошивки | `firmware/master-rs`: `board/mod.rs`, `engine`, `tick`, `cycle`, `watchdog`, `boot_guard`, `restart`, `wamr.rs`, `components/crab_wamr/shim.c`; `crates/crab-kernel` | сильная |
| 2 | Протокол и хранение | `protocol.rs`, `storage.rs`, `board/retain`, `flash`, `usb`, `snapshot`, `coredump`; `crab-debug`; `crab-build` | сильная |
| 3 | Генерация WASM | `crab-codegen` (`wasm/mod.rs`, `user_block.rs`), `crab-blocks`, `crab-sim` | сильная |
| 4 | Сеть и шины прошивки | `modbus.rs`, `bus_cfg`, `board/modbus`, `mqtt`, `net`, `eth`, `netcmd`, `netauth`, `web`, `uart`, `pulse`, `count`, `analog` (2 прогона: шины, затем сеть и веб) | сильная |
| 5 | Модель проекта | `crab-core` (`edit.rs`, `library.rs`, `panel_layout.rs`) | средняя |
| 6 | ИИ и команды | `crab-ai`, `crab-mcp`, `crab-cli` | сильная |
| 7 | Интерфейс | `crab-tauri`, выбранный из `ui/` / `ui-solid`, `crab-web`, `crab-layout` | средняя |
| 8 | Схемы и PDF | `crab-schematic`, `crab-pdf`, `crab-pdf-render` | средняя |
| 9 | Библиотека и периферия | `library/`, `drivers/`, `blocks_src/` (прогон 1); `crab-sparkplug`, `crab-telemetry`, `server/telemetry-worker`, `scripts/telegram-bot`, `crab-netfind` (прогон 2) | лёгкая |

Порядок: 1 → 2 → 3 → 4 → 6, затем 5, 7, 8, 9.

## Что искать

- Шаги 1–4: детерминированный скан, паники и аллокации в рабочем цикле, безопасное состояние выходов, `unsafe`/FFI, проверка внешних данных, CRC, ограниченные буферы и очереди.
- Шаг 3: корректность генерации, порядок вычисления блоков, переполнения.
- Шаг 6: что ИИ может менять без подтверждения, хранение ключа API, права MCP-инструментов.
- Шаги 7–9: лишние абстракции, дублирование, мёртвый код, расхождения `block.toml` / `docs.md` / тестов.

## После каждого шага

- [ ] Разобрать отчёт: «баг» отдельно от «лишний код».
- [ ] Баги чинить сразу, проверять `cargo test -p <crate>`; удаление лишнего — отдельным коммитом.
- [ ] После правок в шагах 1–2 повторить проверку протокола с обеих сторон (прошивка и `crab-debug`).
- [ ] Баги из аудита записывать в `crablogic-inbox/bugs.md`.

## Отдельно проверить

- [ ] `crab-ui-format`: в проверенных `Cargo.toml` от него никто не зависит; возможно, остаток от egui.
- [ ] Что в `crab-tauri` и `crab-layout` осталось только ради egui.
- [ ] После удаления egui обновить `CLAUDE.md` и `Архитектура и план.md` (GUI, крейт `crab-editor`, список крейтов `crab-ai`/`crab-mcp`/`crab-debug`/`crab-schematic`/`crab-sim`/`crab-kernel`/`crab-layout`).
