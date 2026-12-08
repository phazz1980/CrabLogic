# CrabLogic Telegram Bot Worker (Cloudflare Workers + D1)

Серверлес-версия Telegram-бота для сбора сообщений, багов (`/bug`) и пожеланий (`/wish`) через Webhook и управления статусами через HTTPS API.

## Эндпоинты
Все запросы (кроме `GET /health` и `POST /webhook`) требуют заголовок `Authorization: Bearer <API_TOKEN>`:
- `GET /health` — проверка работы (`{"ok": true}`)
- `GET /items` (`?all=1`, `?kind=bug|wish`) — список тикетов из D1
- `GET /export?hours=24` (`&chat=ID`, `&format=text|json`) — выгрузка переписки группы
- `POST /items/<id>/status` (`{"status": "work"|"done", "note": "..."}`) — сменить статус и сразу опубликовать отчёт в Telegram-группе

## Секреты (Cloudflare Workers Secrets)
- `TELEGRAM_BOT_TOKEN` — токен бота
- `WEBHOOK_SECRET` — секрет для заголовка `X-Telegram-Bot-Api-Secret-Token`
- `API_TOKEN` — Bearer-токен для HTTP API
- Опционально: `ALLOWED_CHAT_IDS`, `ADMIN_USER_IDS` (через запятую)
