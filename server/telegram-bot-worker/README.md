# CrabLogic Telegram Bot Worker (Cloudflare Workers + D1)

Серверлес-версия Telegram-бота для сбора сообщений, багов (`/bug`) и пожеланий (`/wish`) через Webhook и управления статусами через HTTPS API.

## Автоматическая проверка webhook

Cloudflare Cron запускает проверку каждые пять минут. Worker сверяет адрес из
`getWebhookInfo` с `WEBHOOK_URL` из wrangler.toml и проверяет подписку на
`message`, `edited_message` и `callback_query`. Если адрес пустой, изменился или
пропали нужные типы обновлений, Worker вызывает `setWebhook` с текущим
`WEBHOOK_SECRET`, сохраняет очередь и повторно запрашивает состояние.
При плановом переносе бота сначала обновите адрес или отключите старый триггер.
Telegram не возвращает секрет в ответе, поэтому проверка не выявляет несовпадение
секрета при правильном адресе и не проверяет обработку команд.

Журнал D1 хранится 30 дней. Статус `ok` означает совпадение настроек,
`restored` — подтверждённое восстановление, `error` — сбой проверки или ремонта.
Поле `detail` содержит причину. После ошибки проверка повторится по расписанию.
Для просмотра последних событий из этой папки выполните

```sh
npx wrangler d1 execute crablogic-tg-bot --remote --command "SELECT datetime(checked_at,'unixepoch') AS utc,status,detail FROM webhook_checks ORDER BY checked_at DESC LIMIT 20"
```

Перед первым развёртыванием на существующей базе примените
`migrations/0002_webhook_checks.sql`. Для новой базы таблица включена в `schema.sql`.
Локальные тесты запускаются командами `node test.mjs` и `node webhook.test.mjs`.

## Эндпоинты
Все запросы (кроме `GET /health` и `POST /webhook`) требуют заголовок `Authorization: Bearer <API_TOKEN>`:
- `GET /health` — проверка работы (`{"ok": true}`)
- `GET /items` (`?all=1`, `?kind=bug|wish`) — список тикетов из D1
- `GET /export?hours=24` (`&chat=ID`, `&format=text|json`) — выгрузка переписки группы
- `POST /items` (`{"chat_id": -100.., "message_id": 264, "kind": "bug"|"wish", "text": "..."}`) — тикет из сообщения чата; `chat_id/message_id` стоят в начале строк `/export`, `text` необязателен
- `POST /items/<id>/status` (`{"status": "work"|"done", "note": "..."}`) — сменить статус: `work` — только реакция ✍ на исходное сообщение, `done` — сводка в группу
- `POST /items/done` (`{"items": [{"id": 1, "note": "..."}]}`) — закрыть несколько тикетов одной сводкой без цитат

Проверка без Telegram и D1: `node test.mjs`

## Вопросы в группе
Каждое обычное сообщение разбирает Workers AI (привязка `AI`). Если это похоже на баг или пожелание, бот отвечает кнопками «Баг / Пожелание / Нет»; нажать может автор или администратор группы. То же в личке боту, но только для участников разрешённой группы; посторонних бот не слушает. В `allowed_updates` вебхука должен быть `callback_query` (по умолчанию есть).

`/del номер` (или `/delete`) в группе — удалить запись насовсем; только администраторы.

Команда без номера или текста (`/del`, `/work`, `/done`, `/bug`, `/wish`) переспрашивает; ответьте на вопрос бота. Список выполненных — `/completed`.

## Секреты (Cloudflare Workers Secrets)
- `TELEGRAM_BOT_TOKEN` — токен бота
- `WEBHOOK_SECRET` — секрет для заголовка `X-Telegram-Bot-Api-Secret-Token`
- `API_TOKEN` — Bearer-токен для HTTP API
- Опционально: `ALLOWED_CHAT_IDS`, `ADMIN_USER_IDS` (через запятую)
