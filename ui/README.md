# CrabLogic UI

Интерфейс настольного приложения CrabLogic: Vite, React 18, TypeScript, Tailwind CSS v4,
компоненты в стиле shadcn/ui, тема Material 3 из одного цвета-источника.
Бэкенд (Tauri-команды) лежит в `crates/crab-tauri`.

## Установка

```
cd ui
npm install
```

## Запуск в браузере

```
npm run dev
```

Откроется `http://localhost:5173`. Без Tauri интерфейс работает на тестовых данных
(маленький проект «насос»), поэтому его можно смотреть и править без сборки бэкенда.

## Запуск внутри Tauri

Из папки бэкенда:

```
cd crates/crab-tauri
cargo tauri dev
```

Tauri запускает фронтенд через `beforeDevCommand` из `tauri.conf.json` (там должна стоять
команда `npm run dev` в папке `ui`). Порт 5173 фиксирован (`strictPort`).

## Проверки

```
npm run build   # проверка типов TypeScript и сборка в dist/
npm test        # юнит-тесты темы (контраст цветов, WCAG >= 4.5)
```

## Структура

- `src/api.ts` — типизированные обёртки над Tauri-командами (`open_project`, `save_project`,
  `project_tree`, `run_command` и др.); вне Tauri возвращают тестовые данные.
- `src/theme/` — палитра Material 3 (`material.ts`), запись в CSS-переменные (`apply.ts`),
  хук темы (`useTheme.ts`).
- `src/components/` — оболочка окна: верхняя панель, левая навигация, дерево проекта,
  правая панель, строка состояния, диалог открытия.
- `src/components/ui/` — небольшие компоненты в духе shadcn/ui (button, card, separator,
  scroll-area, tabs, tooltip).

## Горячие клавиши

- Ctrl+S — сохранить
- Ctrl+Z — отменить, Ctrl+Y — повторить
- Ctrl+O — открыть проект (пока вводом пути)
