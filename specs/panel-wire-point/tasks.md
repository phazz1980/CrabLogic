# Задачи: точка излома провода

- [x] 1. Ядро: `points` в `WireShape`, API точек, `bend()/jogs()` пустые, сеттеры изгибов убраны; тест
      записи/чтения TOML, `rename`, `prune`, старый файл с `bend` читается (`cargo test -p crab-core`).
- [x] 2. Генератор: `route::through`, замена вызовов в `control.rs` и `power.rs`, маркеры `ItemKind::Point`;
      тесты: без точки прямой маршрут, с точкой — ортогонально через неё, не против направления вывода.
- [x] 3. Поиск по клику: `Hit::Point`, `add_point_index`, удаление ручек изгибов; тесты `hit.rs`.
- [x] 4. Tauri: `AddPoint/MovePoint/RemovePoint` вместо `Bend/Jog/JogLevel`; тест через `AppState` (шаг отмены).
- [x] 5. UI: двойной щелчок, перетаскивание точки, Delete и меню «Удалить точку», типы/мок/тесты `ui-shared`; `tsc`, `npm test`.
- [x] 6. Справка: `help/18-panel.md`, `help/09-news.md`; сверка критериев `spec.md`; запуск и осмотр.
