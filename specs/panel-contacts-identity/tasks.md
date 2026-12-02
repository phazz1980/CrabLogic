# Задачи

- [x] 1. Ядро: `bind_contacts` + тест (переименование, перенос load, раскладка, отвязка, ошибки).
- [x] 2. Ядро: реле не питает (`can_feed`), ошибка в `reconnect_power`/`branch_power`; предупреждение
      проверки щита; тесты.
- [x] 3. Ядро: миграция в `Project::migrated`, идемпотентная; тест на панели пользователя.
- [x] 4. Схема: тест `main_contacts_of_a_borrowed_contactor_are_wired_to_the_load_with_lines`
      проходит (панель пользователя после миграции).
- [x] 5. Tauri + UI: поле «Катушка» через `bind_contacts`, выделение на новый id.
- [x] 6. ИИ: установка `of` у контактора через `bind_contacts`.
- [x] 7. Справка по щиту, спеки `panel-coil-device` / `panel-relay-contacts` (ссылка сюда).
- [ ] 8. `cargo fmt`, `cargo clippy --all-targets`, `cargo test`, `npm test`; сборка, проект пользователя в приложении.
