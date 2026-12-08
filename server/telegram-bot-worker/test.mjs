// node test.mjs — status changes against a fake D1 and Telegram.
import assert from "node:assert/strict";
import worker from "./index.js";

const row = (id) => ({ id, kind: "bug", text: `t${id}`, chat_id: -100, src_message_id: id * 10, status: "open" });
const rows = new Map([1, 2, 3].map((id) => [id, row(id)]));
const DB = {
  prepare: (sql) => ({
    bind: (...a) => ({
      first: async () => (rows.has(a[0]) ? { ...rows.get(a[0]) } : null),
      run: async () => void (rows.get(a[2]).status = a[0]),
    }),
  }),
};
const sent = [];
globalThis.fetch = async (url, init) => {
  sent.push([url.split("/").pop(), JSON.parse(init.body)]);
  // getChatMember: user 9 is a group admin, everyone else a plain member.
  const status = JSON.parse(init.body).user_id === 9 ? "administrator" : "member";
  return new Response(JSON.stringify({ result: { status } }));
};
const post = async (path, body) => {
  const req = new Request(`http://x${path}`, {
    method: "POST",
    headers: { Authorization: "Bearer k" },
    body: JSON.stringify(body),
  });
  return (await worker.fetch(req, { DB, API_TOKEN: "k" })).json();
};

await post("/items/1/status", { status: "work" });
assert.deepEqual(sent.map((s) => s[0]), ["setMessageReaction"]);
assert.equal(sent[0][1].message_id, 10);

sent.length = 0;
const res = await post("/items/done", { items: [{ id: 1, note: "fixed" }, { id: 2 }, { id: 9 }] });
assert.deepEqual([res.done, res.skipped, res.announced], [[1, 2], [9], true]);
assert.equal(sent.length, 1);
assert.equal(sent[0][1].reply_parameters, undefined);
assert.match(sent[0][1].text, /#1: fixed[\s\S]*#2: t2/);
const bad = await post("/items", { chat_id: -100, message_id: 5, kind: "toString" });
assert.match(bad.error, /expected/);
// A chat message is offered as a ticket; only the author's button press creates it.
let created = 0;
const chatDb = {
  prepare: (sql) => ({
    bind: () => ({
      first: async () => ({ user_id: 7, user_name: "u", ts: 1, text: "t" }),
      run: async () => {
        if (sql.includes("INTO items")) created++;
        return { meta: { changes: 1, last_row_id: 5 } };
      },
    }),
  }),
};
const env = {
  DB: chatDb,
  WEBHOOK_SECRET: "s",
  ALLOWED_CHAT_IDS: "-100",
  AI: { run: async () => ({ response: "Bug." }) },
};
const hook = async (update) => {
  let job;
  const req = new Request("http://x/webhook", {
    method: "POST",
    headers: { "X-Telegram-Bot-Api-Secret-Token": "s" },
    body: JSON.stringify(update),
  });
  sent.length = 0;
  await worker.fetch(req, env, { waitUntil: (p) => (job = p) });
  await job;
  return sent.map((s) => s[0]);
};
const chat = { id: -100, type: "supergroup" };
const text = "Файл — сохранить всегда не активно";
assert.deepEqual(await hook({ message: { chat, message_id: 3, from: { id: 7 }, text } }), ["sendMessage"]);
assert.equal(sent[0][1].reply_markup.inline_keyboard[0][0].callback_data, "t:bug:3");
const press = (id) => ({ callback_query: { id: "q", data: "t:bug:3", from: { id }, message: { chat, message_id: 4 } } });
assert.deepEqual(await hook(press(8)), ["getChatMember", "answerCallbackQuery"]);
assert.equal(created, 0);
assert.deepEqual(await hook(press(7)), ["editMessageText", "answerCallbackQuery"]);
assert.equal(created, 1);
assert.deepEqual(await hook(press(9)), ["getChatMember", "editMessageText", "answerCallbackQuery"]);
const anon = { chat, message_id: 6, from: { id: 1, is_bot: true }, sender_chat: chat, text };
assert.deepEqual(await hook({ message: anon }), ["sendMessage"]);
assert.deepEqual(await hook({ message: { ...anon, sender_chat: undefined } }), []);
// /del: group admins only.
const del = (from) => ({ message: { chat, message_id: 8, from: { id: from }, text: "/del #5" } });
assert.deepEqual(await hook(del(8)), ["getChatMember", "sendMessage"]);
assert.match(sent[1][1].text, /администратор/);
assert.deepEqual(await hook(del(9)), ["getChatMember", "sendMessage"]);
assert.match(sent[1][1].text, /^Удалено/);
// A cp1251 body is refused before anything is stored or sent.
sent.length = 0;
const cp1251 = new Request("http://x/items/3/status", {
  method: "POST",
  headers: { Authorization: "Bearer k" },
  body: Buffer.from('{"status":"done","note":"òåñò"}', "latin1"),
});
assert.equal((await worker.fetch(cp1251, { DB, API_TOKEN: "k" })).status, 400);
assert.equal(sent.length, 0);
// Private chat: group members are offered a ticket, strangers are ignored.
const status = globalThis.fetch;
const dm = (id) => ({ message: { chat: { id, type: "private" }, message_id: 11, from: { id }, text } });
assert.deepEqual(await hook(dm(9)), ["getChatMember", "sendMessage"]);
globalThis.fetch = async (url, init) => {
  await status(url, init);
  return new Response(JSON.stringify({ result: { status: "left" } }));
};
assert.deepEqual(await hook(dm(12)), ["getChatMember"]);
// A bare command asks for its argument, and the reply completes it.
globalThis.fetch = status;
const say = (text, reply) => ({ message: { chat, message_id: 12, from: { id: 9 }, text, reply_to_message: reply } });
assert.deepEqual(await hook(say("/del")), ["getChatMember", "sendMessage"]);
assert.equal(sent[1][1].reply_markup.force_reply, true);
const question = { message_id: 13, from: { is_bot: true }, text: sent[1][1].text };
assert.deepEqual(await hook(say("5", question)), ["getChatMember", "sendMessage"]);
assert.match(sent[1][1].text, /^Удалено/);
created = 0;
assert.deepEqual(await hook(say("/bug")), ["sendMessage"]);
await hook(say("не сохраняется", { ...question, text: sent[0][1].text }));
assert.equal(sent[0][1].text, "Такая запись уже есть.");
console.log("ok");
