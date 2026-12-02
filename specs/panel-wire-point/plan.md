# План: точка излома провода

## Данные (`crab-core`, `panel_layout.rs`)
`WireShape` получает `points: Vec<(f32, f32)>` (страница, единицы листа, порядок от начала провода к
концу; `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, шаг сетки как у `snap`). Запись
пустеет вместе с проводом. Поля `bend`, `x_from`, `x_to`, `jog_y_*` читаются из старых файлов и не
используются: `bend()` возвращает `None`, `jogs()` — пустые, сеттеры `set_bend/jog/jog_level` убираются.
API: `wire_points(key) -> &[(f32,f32)]`, `add_wire_point(key, index, at)`, `move_wire_point(key, index, to)`,
`remove_wire_point(key, index)`. `rename`/`prune` переносят и чистят точки как остальную форму.

## Маршрут (`crab-schematic`)
`route.rs`: `through(a, b, points, base) -> Vec<(f32,f32)>`: без точек — `base` без ручных правок;
с точками — лестница `a → … → p1 → … → b`: каждая точка принимается по горизонтали и покидается по
вертикали; первый отрезок идёт по `Dir` вывода `a`, последний входит в `b` по его `Dir`; лишние
вырожденные отрезки убираются. Все места, где читаются `layout.bend(..)`/`layout.jogs(..)`
(`control.rs`, `power.rs`) отдают маршрут через `through`; `with_jogs` и поиск `level_index` для
ручных сдвигов убираются.
Точки рисуются маркерами (`ItemKind::Point { key, index }`, круг с контуром) только у выбранного/
наведённого провода и всегда у провода, у которого они есть.
`hit.rs`: ручки изгиба/сдвига (`bend_at`, `jog_seg_at`, `segment_at`, `Hit::Bend/Jog/JogLevel`)
убираются; `Hit::Point { key, index, x, y }` берёт точку (радиус как у порта, выше провода);
`add_point_index(sheet, key, p)` — индекс вставки (по ближайшему отрезку маршрута).

## Команды и UI (`crab-tauri`, `ui`, `ui-shared`)
`PanelEdit::{AddPoint{key,x,y}, MovePoint{key,index,x,y}, RemovePoint{key,index}}` (вместо
`Bend/Jog/JogLevel`), по одному шагу отмены; индекс вставки считает бэкенд (`add_point_index`).
`SheetView.tsx`: двойной щелчок по проводу → `AddPoint`; перетаскивание `Hit::Point` → `MovePoint`
(предпросмотр маркера и лучей); выбранная точка → Delete и пункт меню → `RemovePoint`; прежние
превью `bend/jog` убираются. `ui-shared`: типы `PanelHit`/`PanelLayoutEdit`, мок, тесты.
ИИ: команды ИИ не меняются (формы провода у них нет).

## Риски
- Вход/выход обхода (`detour`) для проводов без точек остаётся; с точками ответственность на пользователе.
- Старые `.crab` с изгибами меняют вид: провода выпрямятся (так и задумано), `help/09-news.md` говорит об этом.
- Группа и «Не нумеровать» работают по ключу провода — не затронуты.
