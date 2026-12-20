import assert from "node:assert/strict";
import worker from "./index.js";

const url = "https://example.org/webhook";
const good = { url };
const missing = { url: "" };
async function check(results, status, detail) {
  const calls = [];
  let log;
  globalThis.fetch = async (path, init) => {
    calls.push(path.split("/").pop());
    if (calls.at(-1) === "setWebhook") {
      assert.deepEqual(JSON.parse(init.body), {
        url, secret_token: "secret", drop_pending_updates: false,
        allowed_updates: ["message", "edited_message", "callback_query"],
      });
    }
    const result = results.shift();
    if (result instanceof Error) throw result;
    return result === 429 ? new Response("secret", { status: 429 }) : Response.json({ ok: true, result });
  };
  const DB = {
    prepare: () => ({ bind: (...values) => values }),
    batch: async entries => { log = entries; },
  };
  const run = worker.scheduled({ scheduledTime: 3000000000 }, {
    DB, WEBHOOK_URL: url, WEBHOOK_SECRET: "secret", TELEGRAM_BOT_TOKEN: "token",
  });
  if (status === "error") await assert.rejects(run, /webhook_check/);
  else await run;
  assert.deepEqual(log, [[3000000, status, detail], [3000000 - 30 * 86400]]);
  assert.deepEqual(calls, ["getWebhookInfo", "setWebhook", "getWebhookInfo"].slice(0, calls.length));
  assert.equal(results.length, 0);
}
await check([good], "ok", "");
await check([missing, true, good], "restored", "missing");
await check([{ url: "https://other.example" }, true, good], "restored", "wrong_url");
await check([{ url, allowed_updates: ["message"] }, true, good], "restored", "updates");
await check([missing, true, missing], "error", "verify_failed");
await check([missing, 429], "error", "setWebhook:429");
await check([new Error("token")], "error", "getWebhookInfo:network");
await check([{}], "error", "invalid_info");
