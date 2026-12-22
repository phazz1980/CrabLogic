# Задачи `scope-capture`

- [x] 1. Протокол `scope add/del/clear/read` и `format_scope_line` в `firmware/master-rs/src/protocol.rs` (+ тесты).
- [x] 2. Фиксированный кольцевой буфер `ScopeState` (4 × 64) в `firmware/master-rs/src/board/snapshot.rs` и подключение в `board/mod.rs`.
- [x] 3. Поддержка `caps=scope`, `Command::Scope`/`ScopeClear` и разбор ответов `scope` через `board_time` в `crates/crab-debug/src/master.rs` (+ тест).
- [x] 4. Автоподписка/отписка числовых выходов в `crates/crab-tauri/src/debug/plots.rs`.
- [x] 5. Проверка тестами `crab-debug` и `crab-master-rs` (host tests).
- [ ] 6. Пересборка и перепрошивка мастера под ESP32 (`firmware/<чип>/`, проверка на живой плате с треугольником 10 мс).
