# План реализации `scope-capture`

## Протокол
- `caps=us,ev,bus,text,scope`
- Команды:
  - `scope add <module> <slot>` → `ok` | `err full` | `err bad slot`
  - `scope del <module> <slot>` → `ok`
  - `scope clear` → `ok`
  - `scope read` → строки `scope <now_ms> <module>:<slot>:<lost> <hex_word>:<ms> ...`, затем `ok`

## Затронутые файлы
- `firmware/master-rs/src/protocol.rs` — `Command::Scope*`, `parse_line`, `format_scope_line`.
- `firmware/master-rs/src/board/snapshot.rs` — `ScopeSample`, `ScopeState` (4 канала × 64 сэмпла = ~2 КБ), `scope_add`, `scope_del`, `scope_clear`, `answer_scope_read`, `record_scope`.
- `firmware/master-rs/src/board/mod.rs` — диспетчеризация `Command::Scope*` и вызов `snapshot::record_scope` при публикации снимка.
- `crates/crab-debug/src/master.rs` — `aux.scope`, `Command::Scope` / `Command::ScopeClear`, опрос `scope read` и разбор в `live.history` через `board_time`.
- `crates/crab-tauri/src/debug/plots.rs` — автоподписка/отписка числовых выходов при `open_plot`/`remove_plot`.

## Риски и ограничения
- На живой плате изменения заработают только после пересборки и перепрошивки мастер-прошивки (`firmware/<чип>/`).
- До 4 одновременных числовых каналов.
