# Telegram-бот: сбор сообщений группы и анализ Claude

Бот пишет текстовые сообщения группы в SQLite (`messages.db`) и по команде отправляет их Claude.

## Установка
1. @BotFather → `/newbot` → токен. Затем `/setprivacy` → **Disable** (иначе бот не видит обычные сообщения в группе).
2. Добавьте бота в группу.
3. `pip install -r requirements.txt`, скопируйте `.env.example` в `.env`, впишите токен и `ANTHROPIC_API_KEY`.
4. `python bot.py`

## Команды в группе
- `/analyze` — сводка за 24 ч.
- `/analyze 6` — за 6 часов.
- `/analyze 48 какие задачи кому назначили?` — свой вопрос по переписке.
- `/id` — показать chat_id и user_id (для `ALLOWED_CHAT_IDS`, `ADMIN_USER_IDS`).

## Выгрузка текстом
`python bot.py export --hours 24 [--chat ID] > chat.txt` — можно отдать файл на анализ в сессию Claude Code.

Бот видит только сообщения, пришедшие после добавления; история до этого недоступна Bot API.
`.env` и `messages.db` в git не коммитить.
