# Telegram-бот

Бот работает как Cloudflare Worker + D1: `server/telegram-bot-worker`. Прежняя версия на Python (`bot.py`,
своя SQLite, служба для VPS) удалена 08.12.2026.

Здесь лежит только локальный `.worker.env` (в `.gitignore`): `WORKER_URL` и `API_TOKEN` для API Worker'а —
`GET $WORKER_URL/items`, `POST $WORKER_URL/items/<id>/status`, `GET $WORKER_URL/export?hours=24` с заголовком
`Authorization: Bearer $API_TOKEN`. Файла нет — скопируйте его с основного ПК.
