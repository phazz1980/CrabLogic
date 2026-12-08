# Telegram-бот: сбор сообщений группы и анализ Claude

Бот сохраняет то, что отмечено командами: баги (`/bug`) в `bugs.md`, пожелания (`/wish`) в `wishes.md`. Всю переписку группы он по умолчанию **не** пишет; чтобы собирать её в SQLite (`messages.db`) для `/analyze`, `/extract` и `export`, задайте `COLLECT_ALL=1` в `.env`.

## Установка
1. @BotFather → `/newbot` → токен. Затем `/setprivacy` → **Disable** (иначе бот не видит обычные сообщения в группе).
2. Добавьте бота в группу.
3. `pip install -r requirements.txt`, скопируйте `.env.example` в `.env`, впишите токен. `ANTHROPIC_API_KEY` необязателен: он нужен только для `/analyze` и `/extract`; без него остальное (сбор, `/bug`, `/wish`, `/list`, `/work`, `/done`) работает, а эти две команды отвечают, что ключ не задан.
4. `python bot.py`

## Команды в группе
(`/analyze`, `/extract` и выгрузка `export` работают только при `COLLECT_ALL=1`.)
- `/analyze` — сводка за 24 ч.
- `/analyze 6` — за 6 часов.
- `/analyze 48 какие задачи кому назначили?` — свой вопрос по переписке.
- `/id` — показать chat_id и user_id (для `ALLOWED_CHAT_IDS`, `ADMIN_USER_IDS`).

## Баги и пожелания
- `/bug текст` и `/wish текст` — записать. Можно ответить командой на чьё-то сообщение: оно попадёт в запись цитатой. Если в ответе выделен фрагмент (Telegram-цитата), в запись попадёт только он, иначе — весь пост.
- `/extract [часы]` — Claude сам находит баги и пожелания в переписке (по умолчанию за 24 ч), дубликаты не добавляются.
- `/list` — незакрытые записи (`[ ]` новая, `[~]` в работе), `/list all` — вместе с закрытыми.
- **Статусы и отчёты.** Запись идёт `[ ]` → `[~]` в работе → `[x]` готово, и при каждом переходе бот пишет в исходную группу («🛠 Баг #N взят в работу», «✅ Баг #N исправлен», «✨ Пожелание #N реализовано») ответом на исходное сообщение. Менять статус можно так (админы, можно из личного чата с ботом):
  - `/work 12 [отчёт]` — взять в работу, `/done 12 [отчёт]` — закрыть; отчёт (что сделано, версия) попадёт в сообщение и строкой `  Отчёт: ...` под записью в файле;
  - вручную или через агента: поставить `[~]` / `[x]` в `bugs.md` / `wishes.md`, при желании добавить строку `  Отчёт: ...` с отступом под записью; бот проверяет файлы раз в 30 секунд и сам публикует статус. Бот должен видеть изменённый файл (запущен на машине с клоном, после `git pull`).
- **Автозапись в файлы:** баги дописываются в `bugs.md`, пожелания — в `wishes.md` (в корне репозитория, раздел «## Из Telegram»; файл создаётся, если его нет), строка вида `- [ ] **текст** (Telegram tg#12@чат:сообщение, дата)`. Имена авторов в файлы **не** пишутся (репозиторий открытый); включить: `WRITE_AUTHORS=1`. Текст записи и id чата в файле остаются — не вставляйте в `/bug` и `/wish` лишнее и помните, что при ответе командой на чужое сообщение его текст попадает в запись. `/done 12` ставит `[x]`. Пути меняются через `BUGS_FILE` / `WISHES_FILE` в `.env`. Бот должен работать на машине с клоном репозитория; в git правки коммитятся вручную.
- `python bot.py items [--all]` — выгрузка в Markdown (для `bugs.md` или анализа в сессии Claude Code).

## Выгрузка текстом
`python bot.py export --hours 24 [--chat ID] > chat.txt` — можно отдать файл на анализ в сессию Claude Code.

Бот видит только сообщения, пришедшие после добавления; история до этого недоступна Bot API.
`.env` и `messages.db` в git не коммитить.

## Перенос бота на другой компьютер
Источник правды — `bugs.md` и `wishes.md` (в git); `messages.db` — только кэш. Бот в строке записи хранит id чата и исходного сообщения: `tg#12@-100123:900`.
1. На старой машине остановите бота, закоммитьте и запушьте `bugs.md` и `wishes.md`.
2. На новой: `git pull`, настройте `.env` (тот же токен), запустите `python bot.py`.
3. При старте бот сам добавляет в пустую базу записи из файлов (номера, статусы, чат для отчётов); существующие строки базы не трогает, поэтому повторных сообщений в группу не будет. Вручную: `python bot.py restore`.
4. Необработанные Telegram-сообщения хранит до 24 часов: если включить бота на новой машине за это время, `/bug` и `/wish` из паузы будут записаны. Два бота с одним токеном одновременно работать не могут.
Не переносится: вся переписка при `COLLECT_ALL=1` (она только в `messages.db`; при необходимости скопируйте файл). Записи старого формата `tg#12,` восстанавливаются без id чата — отчёты о них в группу не уйдут.

## Запуск без сервера: GitHub Actions (приватный репозиторий `crablogic-inbox`)
Записи и расписание живут в приватном репозитории `phazz1980/crablogic-inbox`: там `bugs.md`, `wishes.md`, `state.json` и workflow `telegram-inbox.yml`. Код бота берётся отсюда (`scripts/telegram-bot`, ветка из переменной `TG_BOT_REF`, по умолчанию `main`; пока изменения не в `main`, укажите ветку).
Раз в 30 минут (в :07 и :37) workflow делает `python bot.py once`: забирает накопившиеся команды из Telegram (хранятся до 24 часов), обрабатывает их, объявляет в группе статусы, отмеченные `[~]` / `[x]` в файлах, и коммитит файлы в `main` приватного репозитория. Ответы на команды приходят с задержкой до 30 минут; сразу запустить: Actions → Telegram inbox → Run workflow. Если пуш не удался (конфликт), файлы запуска сохраняются артефактом `telegram-inbox-files`.
Настройка (в `crablogic-inbox`: Settings → Secrets and variables → Actions):
1. Secret `TG_COLLECTOR_TOKEN` — токен бота группы.
2. Variables `TG_ADMIN_USER_IDS`, `TG_ALLOWED_CHAT_IDS` (через запятую; узнать командой `/id`; админов лучше задать — иначе `/work` и `/done` может вызвать любой участник группы), `TG_WRITE_AUTHORS=1` (писать имена авторов: репозиторий приватный), `TG_BOT_REF`.
3. Settings → Actions → General → Workflow permissions → Read and write.
4. Остановите локального бота (`Stop-ScheduledTask -TaskName TgBot`): два потребителя одного токена забирают друг у друга сообщения.
Ограничения: нет истории переписки (`COLLECT_ALL`, `/analyze`, `/extract` недоступны: база на раннере каждый раз пустая; записи восстанавливаются из файлов). Лимит приватного репозитория — 2000 минут в месяц на тарифе Free, бот расходует около 1440 (проверьте в Settings → Billing). GitHub может задерживать или пропускать запуски по расписанию.
`state.json` — последний объявленный статус каждой записи; руками не правьте, коммитьте вместе с файлами.

## Запуск на VPS (systemd + HTTP API, без GitHub)
На VPS бот работает 24/7 (polling): хранит все сообщения, `bugs.md`, `wishes.md` и `state.json` в `/opt/crablogic-bot/data` и поднимает встроенный HTTP API (порт `8765` по умолчанию) для чтения тикетов/переписки и смены статуса с мгновенной публикацией в Telegram-группе.

1. На Ubuntu/Debian VPS запустите скрипт установки:
   ```bash
   curl -fsSL https://raw.githubusercontent.com/phazz1980/CrabLogic/main/scripts/telegram-bot/install-vps.sh | bash
   ```
   Скрипт создаст `/opt/crablogic-bot/data`, `.venv`, `.env` со сгенерированным `API_TOKEN` и systemd-сервис.
2. (Опционально) Если переносите существующие записи из `CrabLogic-inbox`, скопируйте `bugs.md`, `wishes.md` и `state.json` в `/opt/crablogic-bot/data/` до первого запуска (с владельцем `crabbot`).
3. Заполните `/opt/crablogic-bot/CrabLogic/scripts/telegram-bot/.env`:
   - `TELEGRAM_BOT_TOKEN` (обязательно; в `@BotFather` должно быть `/setprivacy` → **Disable**)
   - `ALLOWED_CHAT_IDS`, `ADMIN_USER_IDS`
   - `DATA_DIR=/opt/crablogic-bot/data`, `COLLECT_ALL=1`, `WRITE_AUTHORS=1`, `API_TOKEN=...`, `API_HOST=0.0.0.0`, `API_PORT=8765` скрипт пропишет сам.
4. Если раньше был включён GitHub Actions (`Telegram inbox` в `CrabLogic-inbox`), **отключите** его (**Actions → Disable workflow**), чтобы два экземпляра не забирали обновления с одного токена.
5. Запустите сервис:
   ```bash
   sudo systemctl enable --now crablogic-tg-bot
   journalctl -u crablogic-tg-bot -f
   ```

### HTTP API бота
Все запросы (кроме `GET /health`) требуют заголовок `Authorization: Bearer <API_TOKEN>`:
- `GET /health` — проверка доступности (`{"ok": true}`).
- `GET /items` (`?all=1`, `?kind=bug|wish`) — список тикетов в JSON.
- `GET /export?hours=24` (`&chat=ID`, `&format=text|json`) — выгрузка переписки из `messages.db`.
- `POST /items/<id>/status` — сменить статус и сразу опубликовать отчёт в Telegram-группе:
  ```bash
  curl -X POST https://your-vps.example/items/1/status \
    -H "Authorization: Bearer $API_TOKEN" \
    -H "Content-Type: application/json" \
    -d '{"status":"done","note":"Исправлено в 2.7.4 (коммит abc123)"}'
  ```

Рекомендация по безопасности: не оставляйте HTTP-порт `8765` открытым в интернет без шифрования — поставьте перед ним HTTPS reverse proxy (например, Caddy: `reverse_proxy 127.0.0.1:8765` и `API_HOST=127.0.0.1` в `.env`) или ограничьте порт в файрволе.

Если с VPS недоступен `api.telegram.org` напрямую, задайте в `.env` `TELEGRAM_BASE_URL=https://crablogic-tg-proxy.<ваш-поддомен>.workers.dev` (воркер в `server/tg-proxy-worker`) или `TELEGRAM_PROXY=socks5://...`.

Полезные команды на VPS:
- Статус / перезапуск: `sudo systemctl status crablogic-tg-bot`, `sudo systemctl restart crablogic-tg-bot`
- Обновить код бота: `sudo -u crabbot git -C /opt/crablogic-bot/CrabLogic pull --ff-only && sudo systemctl restart crablogic-tg-bot`
