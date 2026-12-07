# План: окна «Диагностика» и «Значения» (Tauri)

## Данные
- `crab-tauri/src/diag.rs` (новый): `DiagInfo` (строки «подпись — значение — подсказка — предупреждение»,
  листы, модули, стеки) из `crab_debug::Stats`; тексты на русском готовятся в Rust, интерфейс только рисует.
- `DebugFrame.diag: Option<DiagInfo>` (пока плата на связи и отдала статистику); `DebugFrame.vars` — список входов и переменных.
- Команда `debug_reset_stats` → `Command::ResetStats`. Для «Значений» — те же `debug_set`/`debug_release`, что на холсте.

## Интерфейс (`ui/`, `ui-shared/`)
- `ui-shared/src/api.ts`: типы `DiagInfo`, `DebugVar`, `debugResetStats`.
- `ui/src/components/AppBar.tsx`: две кнопки-переключателя при отладке.
- `ui/src/components/DiagnosticsWindow.tsx`, `ValuesWindow.tsx`: плавающие окна (размеры по CLAUDE.md: строки `text-xs`).

## Риски
- Кадр уходит только при изменении: `diag` меняется каждые ~0,5 с — нагрузка мала.
- Имена листов: интерфейс берёт их из своего списка листов, в кадре только номер.
