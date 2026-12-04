# План

Rust (`crates/crab-tauri/src/debug.rs`, слот как `SimSlot`/`MonitorSlot`, регистрация в `lib.rs`):
- `debug_connect(link: Option<String>) -> DebugFrame`: освободить монитор, остановить симуляцию и прежнюю сессию; копия проекта `with_local`, `crab_codegen::prepare` → `Program::build` → `.auto_group_for_board(true)` → `debug_table` → `crab_build::debug_modules`; связь `BoardLink::parse`/`crab_build::project_link`; `MasterSession::start`. Поток-ретранслятор снимает `snapshot()` и шлёт событие `debug` (по изменению, ≤10 Гц).
- `debug_disconnect`, `debug_set(port, value)` (Force), `debug_release(port: Option<String>)` (None = все).
- `DebugFrame{connected, online, status, needs_password, forced: u32, ports: {"блок.порт": {value, forced}}}`.
- `upload(debug=true)`: результат задачи несёт порт, UI подключается сам.
TS (`ui-shared/src/api.ts`, `ui/src/App.tsx`, `AppBar.tsx`): `debugConnect/debugDisconnect/debugSet/debugRelease/onDebug`; кадр отладки превращается в `SimFrame` и идёт в `setSimFrame` (холст и правка значений работают как в симуляции).
Риски: исключительность порта; CRC модулей (`with_local`); `stop()` блокирует — вне потока UI; снять форсировки при отключении.
