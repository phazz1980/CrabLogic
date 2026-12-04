# Задачи
- [x] 1. Rust: `debug.rs` + команды + тест на преобразование Live → DebugFrame (`cargo test -p crab-tauri -q`).
- [x] 2. Rust: взаимоисключение с sim/upload/flash/monitor; цепочка после `upload(debug)`.
- [x] 3. TS: api + `DebugFrame`, подписка, адаптер в `SimFrame` (+ vitest на адаптер).
- [x] 4. UI: кнопка в AppBar (3 состояния), блокировка правки, «Снять все».
- [x] 5. Справка (`help/05-build.md`, `help/09-news.md`).
- [x] 6a. Блокировка правки схемы при отладке и симуляции (`EditLock` в `state.rs`, проверка в `Context::edit`; тест `edits_and_undo_are_refused_while_debug_or_sim_holds_the_project`).
- [ ] 6. Проверка на плате (пользователь).
