# Универсальный контракт выгрузки CrabDashbord (`cl` v2)

Этот документ описывает самоописывающийся протокол экспорта виджетов, настроек страницы и режимов экрана из конструктора **CrabDashbord** в любые внешние программы (CrabLogic, **FLProg Web UI** / `Flprog-Web-UI-Generator`, настольные оболочки, MCP/ИИ и генераторы прошивок).

## 1. Единая схема (`CL.getSchema()`)

Конструктор сам описывает всё, что умеет:
- **Виджеты (`widgets`)** — типы, названия, описания, алиасы, SVG-иконки, размеры по умолчанию, слоты тегов и список редактируемых параметров (`props`).
- **Настройки страницы (`pageProps`)** — декларативный список полей (`text`, `password`, `bool`, `color`, `number`, `select`) с ключами, подписями, значениями по умолчанию и ограничениями.
- **Режимы экрана (`viewModes`)** — пресеты ширины (`desktop`, `tablet`, `tablet-land`, `phone`, `phone-land`) с `id`, `label`, `width` и `iconSvg`.
- **Сетка (`grid`)** — `{ cols, rows, cell }`.

### Пример структуры JSON

```json
{
  "apiVersion": 2,
  "formatVersion": 1,
  "grid": { "cols": 16, "rows": 30, "cell": 20 },
  "widgets": [
    {
      "type": "lamp",
      "title": "Индикатор",
      "description": "...",
      "aliases": ["led"],
      "icon": "lamp",
      "iconSvg": "<svg ...>...</svg>",
      "defaultLayer": 0,
      "size": { "w": 4, "h": 3 },
      "minSize": { "w": 1, "h": 1 },
      "phoneFull": false,
      "tags": [{ "key": "value", "label": "Значение", "type": "bool" }],
      "props": [{ "key": "label", "label": "Подпись", "type": "text", "default": "Индикатор" }]
    }
  ],
  "pageProps": [
    { "key": "title", "label": "Заголовок", "type": "text", "default": "Панель управления" },
    { "key": "password", "label": "Пароль", "type": "password", "default": "" },
    { "key": "system", "label": "Страница «Система»", "type": "bool", "default": true },
    { "key": "bg", "label": "Фон", "type": "color", "default": "" },
    { "key": "cardBg", "label": "Цвет карточек", "type": "color", "default": "" },
    { "key": "cardInherit", "label": "Карточки как фон панели", "type": "bool", "default": false },
    { "key": "tiles", "label": "Плитки под виджетами", "type": "bool", "default": true },
    { "key": "rows", "label": "Высота (рядов)", "type": "number", "default": 30, "min": 16, "max": 48, "step": 1 },
    {
      "key": "theme",
      "label": "Тема",
      "type": "select",
      "default": "light",
      "options": [
        { "value": "light", "label": "Светлая" },
        { "value": "dark", "label": "Тёмная" }
      ]
    },
    { "key": "soundTag", "label": "Тег вызова звука", "type": "text", "default": "" },
    { "key": "notifyTag", "label": "Тег уведомления", "type": "text", "default": "" }
  ],
  "viewModes": [
    { "id": "desktop", "label": "Ширина компьютера", "width": 1370, "iconSvg": "<svg ...>...</svg>" }
  ]
}
```

## 2. Статическая выгрузка (без браузера)

Для кодогенераторов, сборщиков прошивок и MCP используйте скрипт экспорта:

```powershell
# Записать полный манифест рядом с конструктором: dashboard.manifest.json
node crates/crab-web/src/dashbord/tools/export-manifests.js

# Вывести JSON в stdout
node crates/crab-web/src/dashbord/tools/export-manifests.js --stdout

# Записать в указанный файл (например, в корень проекта хоста)
node crates/crab-web/src/dashbord/tools/export-manifests.js --out path/to/dashboard.manifest.json
```

В самом конструкторе кнопка выгрузки манифеста (`#bExportMan`) также сохраняет `dashboard.manifest.json` с учётом активного фильтра `configure`.

## 3. Протокол `postMessage` и `CrabDashHost.mount()`

### Сообщения от конструктора хосту (`iframe -> parent`)

| Сообщение | Когда отправляется | Полезная нагрузка |
| --- | --- | --- |
| `cl: "ready"` | Сразу после запуска | `{ apiVersion: 2, formatVersion: 1, manifests, pageProps, viewModes, schema, panel, view }` |
| `cl: "schema"` | После `configure` или `getSchema` | `{ apiVersion: 2, formatVersion: 1, schema, manifests, pageProps, viewModes }` |
| `cl: "panel"` | При правках (с debounce) и в ответ на `get` | `{ panel }` — полный JSON панели |
| `cl: "view"` | При смене режима правки, ширины, страницы, темы | `{ view: { edit, width, page, theme } }` |
| `cl: "write"` | Нажатие кнопки/переключателя/ввода пользователем | `{ tag, value, widget }` |
| `cl: "key"` | `Ctrl+Z` / `Ctrl+Shift+Z` в режиме `?embed=1` | `{ code: "KeyZ", shift }` |

### Сообщения от хоста конструктору (`parent -> iframe`)

| Сообщение | Назначение |
| --- | --- |
| `{ cl: "configure", allowedWidgets, hiddenPageProps, customPageProps }` | Фильтрует виджеты, скрывает лишние поля страницы и добавляет свои поля. В ответ приходит `cl: "schema"`. |
| `{ cl: "getSchema" }` | Запрашивает актуальную схему `cl: "schema"`. |
| `{ cl: "load", panel, resetHistory, silent }` | Загружает модель панели в редактор. |
| `{ cl: "get" }` | Запрашивает текущий JSON панели (`cl: "panel"`). |
| `{ cl: "setPageProps", patch }` | Применяет поля настроек страницы (`title`, `password`, `system`, `bg`, `cardBg`, `cardInherit`, `tiles`, `rows`, `theme`, `soundTag`, `notifyTag` и поля из `customPageProps`). |
| `{ cl: "view", edit, width, page, theme }` | Переключает режим правки, ширину (`viewModes[].id`), активную страницу или тему. |
| `{ cl: "hostTheme", mode, vars, syncPanel }` | Наследует тему оболочки хоста: `mode` (`"light"` \| `"dark"`), `vars` (цвета `bg`, `panel`, `card`, `surface`, `line`, `text`, `muted`, `accent`, `onAccent`, `accentSoft`, `hover`, `ok`, `bad`, `dangerBg`, `dangerBorder`, `dangerText`, `toastBg`, `toastText`, `radius` или `--e-*`), `syncPanel` (опционально синхронизировать тему самой панели). |
| `{ cl: "add", type, x, y }` | Добавляет виджет типа `type`. |
| `{ cl: "drop", type, id, x, y }` | Обрабатывает перетаскивание нового виджета или неразмещённого блока из панели хоста. |
| `{ cl: "select", id, openProps }` | Выделяет виджет (и открывает диалог свойств). |
| `{ cl: "values", values }` | Подаёт живые значения тегов на холст. |
| `{ cl: "status", state, message }` | Обновляет статус связи (`connected` / `disconnected` / `error`). |

## 4. Что перенести в репозиторий `phazz1980/CrabDashbord`

Файлы универсального ядра в `crates/crab-web/src/dashbord/` полностью самодостаточны (без зависимости от CrabLogic):
- `src/core.js` — `CL.API_VERSION = 2`, `CL.PAGE_PROPS`, `CL.VIEW_MODES`, `CL.getManifests(opts)`, `CL.getPageSchema(opts)`, `CL.getViewModes()`, `CL.getSchema(opts)`
- `src/editor.js` — поддержка `cl: "configure"`, `cl: "getSchema"`, `cl: "view"`, `cl: "hostTheme"`, расширенный `setPageProps` (`cardInherit`, `soundTag`, `notifyTag`, `customPageProps`), экспорт `dashboard.manifest.json`
- `src/editor.css` — тёмная палитра оболочки редактора и полная параметризация через CSS-переменные `--e-*`
- `src/host-sdk.js` — `CrabDashHost.mount()` v2 с поддержкой `opts.configure`, `opts.hostTheme`, `opts.onSchema`, `opts.onView`, `host.configure()`, `host.setHostTheme()`, `host.getSchema()`
- `tools/export-manifests.js` — CLI-утилита выгрузки полного `dashboard.manifest.json`

*(Файл `src/crab-bridge.js` относится только к бэкенду CrabLogic и в чистый `CrabDashbord` не переносится.)*

## 5. Как обновить **FLProg Web UI** (`Flprog-Web-UI-Generator`)

1. **Обновите встроенные файлы CrabDashbord** из `phazz1980/CrabDashbord` (или из `crates/crab-web/src/dashbord/`: `index.html`, `view.html`, `src/core.js`, `src/widgets.js`, `src/adapters.js`, `src/editor.js`, `src/editor.css`, `src/core.css`, `src/host-sdk.js`).
2. **Уберите захардкоженные списки виджетов и настроек страницы** — используйте `onReady` и `onSchema` из `CrabDashHost.mount()`:
   - Панель виджетов стройте из `schema.widgets` (`type`, `title`, `description`, `iconSvg`).
   - Панель настроек страницы стройте циклом по `schema.pageProps` (`type`: `text`, `password`, `bool`, `color`, `number`, `select`).
   - Переключатели ширины экрана берите из `schema.viewModes` (`id`, `label`, `iconSvg`).
3. **Задайте возможности вашей прошивки через `configure`** — передайте в `CrabDashHost.mount()` список поддерживаемых вашим генератором типов виджетов (`allowedWidgets`), список лишних полей (`hiddenPageProps`, например `["soundTag", "notifyTag"]` если не реализованы) и при необходимости свои поля (`customPageProps`).
4. **Изменения настроек отправляйте через `host.setPageProps({ [prop.key]: value })`**, а переключение ширины/темы — через `host.setView({ width, theme })`.

### Готовый пример подключения в FLProg Web UI (React / TypeScript)

```tsx
const host = CrabDashHost.mount(containerEl, {
  url: "/dashbord/index.html?embed=1&nostorage=1",
  configure: {
    allowedWidgets: ["lamp", "button", "number", "setpoint", "trend", "switch", "slider", "gauge", "tank", "text", "text_input", "label"],
    hiddenPageProps: ["soundTag", "notifyTag"],
    customPageProps: [
      { key: "refreshMs", label: "Период опроса, мс", type: "number", default: 1000, min: 100, max: 60000, step: 100 }
    ]
  },
  hostTheme: {
    mode: isDark ? "dark" : "light",
    vars: { bg: "#111418", panel: "#181c22", text: "#e2e8f0", accent: "#60a5fa" }
  },
  onReady: ({ schema, panel, view }) => {
    setSchema(schema);   // schema.widgets, schema.pageProps, schema.viewModes
    setPanel(panel);
    setView(view);
  },
  onSchema: ({ schema }) => {
    // Придёт сразу после применения configure() с отфильтрованными виджетами и добавленными customPageProps
    setSchema(schema);
  },
  onView: (nextView) => setView(nextView),
  onChange: (nextPanel) => {
    setPanel(nextPanel);
    regenerateFirmwareWebUi(nextPanel); // ваш генератор скетча/прошивки
  }
});
```

При статической генерации на сервере/сборке читайте `dashboard.manifest.json`, полученный через `node tools/export-manifests.js`, чтобы валидировать типы виджетов, слоты тегов (`tags`) и свойства (`props`) без запуска браузера.
