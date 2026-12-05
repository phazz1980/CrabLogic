# CrabLogic telemetry worker

Cloudflare Worker + D1: принимает анонимную статистику (`POST /v1/events`) и показывает дашборд (`GET /?token=...`).
IP не читается и не пишется; страна берётся из заголовка `cf-ipcountry`. Спека: `specs/telemetry/`.

## Развёртывание

```sh
cd server/telemetry-worker
npm install
npx wrangler login
npx wrangler d1 create crablogic-telemetry        # id базы вписать в wrangler.toml (database_id)
npx wrangler d1 execute crablogic-telemetry --remote --file schema.sql
npx wrangler secret put DASH_TOKEN                # длинный случайный токен владельца
npx wrangler deploy
```

Локально: `npx wrangler d1 execute crablogic-telemetry --local --file schema.sql`, затем `npx wrangler dev`.

Проверка:

```sh
curl -X POST http://localhost:8787/v1/events -d '{"install_id":"0123456789abcdef0123456789abcdef","v":1,"events":[{"type":"ping","version":"2.6.0","os":"windows"}]}'
curl "http://localhost:8787/?token=<DASH_TOKEN>"
```

## Свой домен

Домен должен быть в Cloudflare (DNS). Добавить в `wrangler.toml`:

```toml
routes = [{ pattern = "stats.example.com", custom_domain = true }]
```

и снова `npx wrangler deploy` (или Dashboard: Workers - crablogic-telemetry - Settings - Domains). Адрес `workers.dev` в РФ может не открываться, поэтому клиенту дают свой домен.

## Тесты

`npx vitest run`, `npx tsc --noEmit`.
