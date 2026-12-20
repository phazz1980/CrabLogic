const RANK = { open: 0, work: 1, done: 2 };
const STATUS_ICON = { open: "⬜️", work: "🛠", done: "✅" };
const KIND_ICON = { bug: "🐞", wish: "💡" };
const KINDS = { bug: "Баги", wish: "Пожелания" };
const TG_LIMIT = 4000;
const MAX_PROMPT_CHARS = 400_000;

function timingSafeEqual(a, b) {
  const enc = new TextEncoder();
  const ba = enc.encode(String(a || ""));
  const bb = enc.encode(String(b || ""));
  if (ba.length !== bb.length) return false;
  let diff = 0;
  for (let i = 0; i < ba.length; i++) diff |= ba[i] ^ bb[i];
  return diff === 0;
}

function jsonResp(payload, status = 200) {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8" },
  });
}

// Strict UTF-8: a cp1251 body from a Windows shell must not reach the group as "�" garbage.
async function readJson(request) {
  try {
    const utf8 = new TextDecoder("utf-8", { fatal: true });
    return JSON.parse(utf8.decode(await request.arrayBuffer()));
  } catch {
    return null;
  }
}

function parseIdSet(raw) {
  const set = new Set();
  for (const part of String(raw || "").split(",")) {
    const s = part.trim();
    if (s) {
      const n = Number(s);
      if (Number.isInteger(n)) set.add(n);
    }
  }
  return set;
}

async function tgCall(env, method, payload) {
  const res = await fetch(`https://api.telegram.org/bot${env.TELEGRAM_BOT_TOKEN}/${method}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  if (!res.ok) {
    const body = await res.text().catch(() => "");
    console.error(`Telegram ${method} failed: ${res.status} ${body}`);
  }
  return res.ok;
}

async function replyText(env, chatId, text, replyToId = null) {
  let ok = true;
  for (let i = 0; i < text.length; i += TG_LIMIT) {
    const payload = { chat_id: chatId, text: text.slice(i, i + TG_LIMIT) };
    if (replyToId && i === 0) {
      payload.reply_parameters = { message_id: replyToId, allow_sending_without_reply: true };
    }
    ok = (await tgCall(env, "sendMessage", payload)) && ok;
  }
  return ok;
}

function messageLink(chatId, messageId) {
  const s = chatId != null ? String(chatId) : "";
  if (s.startsWith("-100") && messageId) {
    return `https://t.me/c/${s.slice(4)}/${messageId}`;
  }
  return null;
}

function escapeHtml(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function formatItemBlock(r, showKind = false) {
  const icon = STATUS_ICON[r.status] || "⬜️";
  const prefix = showKind && KIND_ICON[r.kind] ? `${icon}${KIND_ICON[r.kind]}` : icon;
  const link = messageLink(r.chat_id, r.src_message_id);
  const meta = [`${prefix} <b><code>#${r.id}</code></b>`, `<i>${fmtDateRu(r.ts)}</i>`];
  if (r.author && r.author !== "Group (@GroupAnonymousBot)") {
    meta.push(`<i>${escapeHtml(r.author)}</i>`);
  }
  if (link) {
    meta.push(`<a href="${link}">сообщение ↗</a>`);
  }
  const rawBody = (r.text || "").trim();
  const clipped = rawBody.length > 1200 ? `${rawBody.slice(0, 1199)}…` : rawBody;
  const inner = r.status === "done" ? `<s>${escapeHtml(clipped)}</s>` : escapeHtml(clipped);
  const expandable = clipped.length > 160 || clipped.split(/\r?\n/).length > 2;
  const quoteTag = expandable ? "<blockquote expandable>" : "<blockquote>";
  let itemBlock = `${meta.join(" · ")}\n${quoteTag}${inner}</blockquote>`;
  if (r.note) {
    itemBlock += `\n💬 <i>Отчёт: ${escapeHtml(r.note)}</i>`;
  }
  return itemBlock;
}

async function sendList(env, chatId, replyToId, mode = "open") {
  const blocks = [];
  const pushOpenKind = async (kind) => {
    const { results } = await env.DB.prepare(
      "SELECT id, kind, text, author, chat_id, src_message_id, ts, status, note FROM items WHERE kind=? AND status!='done' ORDER BY id"
    )
      .bind(kind)
      .all();
    const rows = results || [];
    blocks.push(`${KIND_ICON[kind]} <b><u>${escapeHtml(KINDS[kind])} (${rows.length})</u></b>`);
    if (rows.length === 0) {
      blocks.push("<i>(пусто)</i>");
      return;
    }
    for (const r of rows) blocks.push(formatItemBlock(r, false));
  };
  const pushDone = async () => {
    const { results } = await env.DB.prepare(
      "SELECT id, kind, text, author, chat_id, src_message_id, ts, status, note FROM items WHERE status='done' ORDER BY id DESC LIMIT 10"
    ).all();
    const rows = results || [];
    blocks.push(`✅ <b><u>Выполненные (последние 10)</u></b>`);
    if (rows.length === 0) {
      blocks.push("<i>(пусто)</i>");
      return;
    }
    for (const r of rows) blocks.push(formatItemBlock(r, true));
  };

  if (mode === "bugs") {
    await pushOpenKind("bug");
  } else if (mode === "wishes") {
    await pushOpenKind("wish");
  } else if (mode === "done") {
    await pushDone();
  } else if (mode === "all") {
    await pushOpenKind("bug");
    await pushOpenKind("wish");
    await pushDone();
  } else {
    await pushOpenKind("bug");
    await pushOpenKind("wish");
  }
  await replyHtml(env, chatId, blocks, replyToId);
}

async function replyHtml(env, chatId, blocks, replyToId = null) {
  const chunks = [];
  let cur = "";
  for (const block of blocks) {
    const add = cur ? `\n\n${block}` : block;
    if (cur && cur.length + add.length > TG_LIMIT) {
      chunks.push(cur);
      cur = block;
    } else {
      cur += add;
    }
  }
  if (cur) chunks.push(cur);
  for (let i = 0; i < chunks.length; i++) {
    const payload = {
      chat_id: chatId,
      text: chunks[i],
      parse_mode: "HTML",
      link_preview_options: { is_disabled: true },
    };
    if (replyToId && i === 0) {
      payload.reply_parameters = { message_id: replyToId, allow_sending_without_reply: true };
    }
    await tgCall(env, "sendMessage", payload);
  }
}

function summaryLine(item) {
  const text = item.note || (item.text || "").trim().split(/\r?\n/)[0].slice(0, 200);
  return `${KIND_ICON[item.kind] || "•"} #${item.id}: ${text}`;
}

// One plain message per chat for all closed items, not a reply to each source message.
async function publishDone(env, items) {
  const chats = new Map();
  for (const item of items) {
    if (item.chat_id == null) continue;
    if (!chats.has(item.chat_id)) chats.set(item.chat_id, []);
    chats.get(item.chat_id).push(summaryLine(item));
  }
  let ok = chats.size > 0;
  for (const [chatId, lines] of chats) {
    ok = (await replyText(env, chatId, `✅ Сделано:\n\n${lines.join("\n\n")}`)) && ok;
  }
  return ok;
}

// "In work" is only a reaction on the source message, no text.
async function reactInWork(env, item) {
  if (item.chat_id == null || !item.src_message_id) return false;
  return tgCall(env, "setMessageReaction", {
    chat_id: item.chat_id,
    message_id: item.src_message_id,
    reaction: [{ type: "emoji", emoji: "✍" }],
  });
}

async function updateStatus(env, id, newStatus, note) {
  const item = await env.DB.prepare(
    "SELECT id, kind, text, chat_id, src_message_id, status FROM items WHERE id=?"
  )
    .bind(id)
    .first();
  if (!item) return { outcome: "missing" };
  if ((RANK[item.status] ?? 0) >= (RANK[newStatus] ?? 0)) {
    return { outcome: "conflict" };
  }
  await env.DB.prepare("UPDATE items SET status=?, note=? WHERE id=?")
    .bind(newStatus, note, id)
    .run();
  return { outcome: "ok", item: { ...item, status: newStatus, note } };
}

async function setStatus(env, id, newStatus, note) {
  const res = await updateStatus(env, id, newStatus, note);
  if (res.outcome !== "ok") return res;
  let announced = false;
  try {
    announced =
      newStatus === "work" ? await reactInWork(env, res.item) : await publishDone(env, [res.item]);
  } catch (e) {
    console.error(`announce failed: ${e}`);
  }
  return { outcome: "ok", announced };
}

function formatAuthor(user) {
  if (!user) return "?";
  const name = [user.first_name, user.last_name].filter(Boolean).join(" ") || "?";
  return user.username ? `${name} (@${user.username})` : name;
}

function fmtDateRu(ts) {
  const d = new Date(ts * 1000);
  const dd = String(d.getUTCDate()).padStart(2, "0");
  const mm = String(d.getUTCMonth() + 1).padStart(2, "0");
  return `${dd}.${mm}.${d.getUTCFullYear()}`;
}

function fmtDateTime(ts) {
  return new Date(ts * 1000).toISOString().slice(0, 16).replace("T", " ");
}

async function createItem(env, chatId, messageId, kind, text) {
  const msg = await env.DB.prepare(
    "SELECT user_name, ts, text FROM messages WHERE chat_id=? AND message_id=?"
  )
    .bind(chatId, messageId)
    .first();
  if (!msg) return { outcome: "missing" };
  const res = await env.DB.prepare(
    "INSERT OR IGNORE INTO items (kind, text, author, chat_id, src_message_id, ts, source) VALUES (?,?,?,?,?,?,?)"
  )
    .bind(kind, text || msg.text, msg.user_name, chatId, messageId, msg.ts, "chat")
    .run();
  if (!res.meta.changes) return { outcome: "conflict" };
  return { outcome: "ok", id: res.meta.last_row_id };
}

const CLASSIFY_PROMPT =
  "Ты разбираешь чат пользователей программы CrabLogic (визуальное программирование микроконтроллеров). " +
  "Ответь одним словом. bug — сообщение прямо описывает неисправность программы или прошивки. " +
  "wish — прямо просит добавить или изменить что-то в программе. " +
  "no — всё остальное: вопросы как пользоваться, болтовня, благодарности, ответы, сомнения.";

// Asks in the group right away; the ticket appears only after a button press.
async function offerTicket(env, chatId, messageId, text) {
  if (!env.AI || text.length < 20) return;
  const out = await env.AI.run("@cf/meta/llama-3.3-70b-instruct-fp8-fast", {
    messages: [
      { role: "system", content: CLASSIFY_PROMPT },
      { role: "user", content: text.slice(0, 2000) },
    ],
    max_tokens: 5,
    temperature: 0,
  });
  const kind = String(out?.response || "").toLowerCase().match(/^\W*(bug|wish)\b/)?.[1];
  if (!kind) return;
  const button = (label, k) => ({ text: label, callback_data: `t:${k}:${messageId}` });
  await tgCall(env, "sendMessage", {
    chat_id: chatId,
    text: kind === "bug" ? "Похоже на баг. Записать?" : "Похоже на пожелание. Записать?",
    disable_notification: true,
    reply_parameters: { message_id: messageId, allow_sending_without_reply: true },
    reply_markup: {
      inline_keyboard: [[button("🐞 Баг", "bug"), button("💡 Пожелание", "wish"), button("✖ Нет", "no")]],
    },
  });
}

async function chatMember(env, chatId, userId) {
  const res = await fetch(`https://api.telegram.org/bot${env.TELEGRAM_BOT_TOKEN}/getChatMember`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ chat_id: chatId, user_id: userId }),
  });
  const body = await res.json().catch(() => null);
  return body?.result;
}

async function isChatAdmin(env, chatId, userId) {
  return ["creator", "administrator"].includes((await chatMember(env, chatId, userId))?.status);
}

// Anyone can write to a bot privately, so only members of an allowed group are listened to there.
async function isGroupMember(env, userId) {
  for (const groupId of parseIdSet(env.ALLOWED_CHAT_IDS)) {
    const m = await chatMember(env, groupId, userId);
    if (["creator", "administrator", "member"].includes(m?.status) || m?.is_member) return true;
  }
  return false;
}

async function handleButton(env, q) {
  const data = String(q.data || "").match(/^t:(bug|wish|no):(\d+)$/);
  const chatId = q.message?.chat?.id;
  const answer = (text) => tgCall(env, "answerCallbackQuery", { callback_query_id: q.id, text });
  // In a private chat only stored (group members') messages can turn into tickets.
  const own = q.message?.chat?.type === "private" && chatId === q.from.id;
  if (!data || !(own || parseIdSet(env.ALLOWED_CHAT_IDS).has(chatId))) return answer();
  const [, kind, id] = data;
  const msg = await env.DB.prepare("SELECT user_id FROM messages WHERE chat_id=? AND message_id=?")
    .bind(chatId, Number(id))
    .first();
  const allowed =
    q.from.id === msg?.user_id ||
    parseIdSet(env.ADMIN_USER_IDS).has(q.from.id) ||
    (await isChatAdmin(env, chatId, q.from.id));
  if (!allowed) {
    return answer("Ответить может автор сообщения или администратор.");
  }
  const target = { chat_id: chatId, message_id: q.message.message_id };
  if (kind === "no") {
    await tgCall(env, "deleteMessage", target);
    return answer();
  }
  const res = await createItem(env, chatId, Number(id), kind, "");
  const text =
    res.outcome === "ok"
      ? `Записано: ${kind === "bug" ? "баг" : "пожелание"} #${res.id}`
      : "Такая запись уже есть.";
  await tgCall(env, "editMessageText", { ...target, text });
  return answer();
}

// A command without its argument asks for it; the reply to that question completes the command.
const ASKED = /^Напишите (?:номер|текст) для \/(del|delete|work|done|bug|wish)$/;

function askArg(env, m, cmd, what) {
  return tgCall(env, "sendMessage", {
    chat_id: m.chat.id,
    text: `Напишите ${what} для /${cmd}`,
    reply_parameters: { message_id: m.message_id, allow_sending_without_reply: true },
    reply_markup: { force_reply: true, selective: true },
  });
}

async function handleUpdate(env, update) {
  if (update.callback_query) return handleButton(env, update.callback_query);
  const m = update.message || update.edited_message;
  if (!m || !m.chat) return;
  const rawText = m.text || m.caption || "";
  if (!rawText) return;

  const allowedChats = parseIdSet(env.ALLOWED_CHAT_IDS);
  const admins = parseIdSet(env.ADMIN_USER_IDS);
  const chatId = m.chat.id;
  const userId = m.from ? m.from.id : null;
  // Fail closed: an empty ALLOWED_CHAT_IDS allows no chat.
  const chatOk = allowedChats.has(chatId);
  const staffOk = chatOk || (m.chat.type === "private" && userId !== null && admins.has(userId));
  const canReport = async () =>
    chatOk || (m.chat.type === "private" && userId !== null && (await isGroupMember(env, userId)));

  const asked =
    !rawText.startsWith("/") &&
    m.reply_to_message?.from?.is_bot &&
    m.reply_to_message.text?.match(ASKED)?.[1];
  // The reply to our question is the argument itself, not a quote to record.
  const quotedMessage = asked ? null : m.reply_to_message;
  const cmdMatch = (asked ? `/${asked} ${rawText}` : rawText).match(/^\/([a-zA-Z0-9_]+)(?:@\w+)?(?:\s+([\s\S]*))?$/);
  if (cmdMatch) {
    const cmd = cmdMatch[1].toLowerCase();
    const argStr = (cmdMatch[2] || "").trim();

    if (cmd === "id") {
      await replyText(env, chatId, `chat_id: ${chatId}\nuser_id: ${userId ?? "?"}`, m.message_id);
      return;
    }

    if (cmd === "bug" || cmd === "wish") {
      if (!(await canReport())) return;
      let text = argStr;
      let src = m.message_id;
      if (quotedMessage) {
        src = quotedMessage.message_id;
        const quoted =
          (m.quote && m.quote.text) ||
          quotedMessage.text ||
          quotedMessage.caption ||
          "";
        text = text ? `${text}\n> ${quoted}`.trim() : quoted;
      }
      if (!text) {
        await askArg(env, m, cmd, "текст");
        return;
      }
      const dup = await env.DB.prepare(
        "SELECT 1 FROM items WHERE kind=? AND text=? AND status!='done'"
      )
        .bind(cmd, text)
        .first();
      if (dup) {
        await replyText(env, chatId, "Такая запись уже есть.", m.message_id);
        return;
      }
      const now = Math.floor(Date.now() / 1000);
      const author = formatAuthor(m.from);
      const res = await env.DB.prepare(
        "INSERT OR IGNORE INTO items (kind, text, author, chat_id, src_message_id, ts, source) VALUES (?,?,?,?,?,?,?)"
      )
        .bind(cmd, text, author, chatId, src, now, "user")
        .run();
      // The unique index (kind, chat_id, src_message_id) catches concurrent duplicates.
      if (!res.meta.changes) {
        await replyText(env, chatId, "Такая запись уже есть.", m.message_id);
        return;
      }
      const id = res.meta.last_row_id;
      await replyText(
        env,
        chatId,
        `Записано: ${cmd === "bug" ? "баг" : "пожелание"} #${id}`,
        m.message_id
      );
      return;
    }

    if (cmd === "bugs" || cmd === "wishes" || cmd === "completed") {
      if (!staffOk) return;
      const mode = cmd === "completed" ? "done" : cmd;
      await sendList(env, chatId, m.message_id, mode);
      return;
    }

    if (cmd === "list") {
      if (!staffOk) return;
      const arg = (argStr.split(/\s+/)[0] || "").toLowerCase();
      const modeMap = { bugs: "bugs", wishes: "wishes", done: "done", completed: "done", all: "all" };
      await sendList(env, chatId, m.message_id, modeMap[arg] || "open");
      return;
    }

    if (cmd === "del" || cmd === "delete") {
      if (!staffOk) return;
      // An anonymous admin posts on behalf of the group itself.
      const allowed =
        m.sender_chat?.id === chatId ||
        (userId !== null && (admins.has(userId) || (await isChatAdmin(env, chatId, userId))));
      if (!allowed) {
        await replyText(env, chatId, "Команда доступна только администраторам.", m.message_id);
        return;
      }
      const idNum = Number(argStr.replace(/^#/, ""));
      if (!Number.isInteger(idNum) || idNum <= 0) {
        await askArg(env, m, cmd, "номер");
        return;
      }
      const item = await env.DB.prepare("SELECT id, kind, text FROM items WHERE id=?").bind(idNum).first();
      if (item) await env.DB.prepare("DELETE FROM items WHERE id=?").bind(idNum).run();
      // The reply keeps the text, so a wrong number can be re-added by hand.
      await replyText(env, chatId, item ? `Удалено ${summaryLine(item)}` : "Нет такой записи.", m.message_id);
      return;
    }

    if (cmd === "work" || cmd === "done") {
      if (!staffOk) return;
      if (admins.size === 0) {
        await replyText(env, chatId, "Администраторы бота не настроены, команда отключена.", m.message_id);
        return;
      }
      if (userId === null || !admins.has(userId)) {
        await replyText(env, chatId, "Команда доступна только администраторам бота.", m.message_id);
        return;
      }
      const parts = argStr.split(/\s+/);
      const idNum = Number((parts[0] || "").replace(/^#/, ""));
      if (!Number.isInteger(idNum) || idNum <= 0) {
        await askArg(env, m, cmd, "номер");
        return;
      }
      const note = argStr.slice(parts[0].length).trim();
      const res = await setStatus(env, idNum, cmd, note);
      if (res.outcome !== "ok") {
        await replyText(
          env,
          chatId,
          "Нет такой записи или она уже в этом (или более позднем) статусе.",
          m.message_id
        );
      }
      return;
    }
    return;
  }

  // Collect ordinary group messages
  if ((m.from?.is_bot && m.sender_chat?.id !== chatId) || !(await canReport())) return;
  if (update.edited_message) return;
  const author = formatAuthor(m.from);
  const replyTo = m.reply_to_message ? m.reply_to_message.message_id : null;
  await env.DB.prepare(
    "INSERT OR REPLACE INTO messages (chat_id, message_id, chat_title, user_id, user_name, ts, text, reply_to) VALUES (?,?,?,?,?,?,?,?)"
  )
    .bind(
      chatId,
      m.message_id,
      m.chat.title || String(chatId),
      userId,
      author,
      m.date || Math.floor(Date.now() / 1000),
      rawText,
      replyTo
    )
    .run();
  await offerTicket(env, chatId, m.message_id, rawText);
}

async function checkWebhook(env) {
  const { TELEGRAM_BOT_TOKEN: token, WEBHOOK_SECRET: secret, WEBHOOK_URL: url } = env;
  if (!token || !secret || !url?.startsWith("https://")) throw new Error("config");
  const updates = ["message", "edited_message", "callback_query"];
  async function call(method, body = {}) {
    // Never propagate a fetch error containing the token or a Telegram response body.
    const res = await fetch(`https://api.telegram.org/bot${token}/${method}`, {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body), signal: AbortSignal.timeout(15000),
    }).catch(() => null);
    if (!res) throw new Error(method + ":network");
    const data = await res.json().catch(() => null);
    if (!res.ok || data?.ok !== true) throw new Error(method + ":" + res.status);
    return data.result;
  }
  function mismatch(info) {
    if (typeof info?.url !== "string") throw new Error("invalid_info");
    if (!info.url) return "missing";
    if (info.url !== url) return "wrong_url";
    const allowed = info.allowed_updates;
    if (allowed?.length && !updates.every(type => allowed.includes(type))) return "updates";
    return "";
  }
  const reason = mismatch(await call("getWebhookInfo"));
  if (!reason) return "";
  const saved = await call("setWebhook", {
    url, secret_token: secret, allowed_updates: updates, drop_pending_updates: false,
  });
  if (saved !== true || mismatch(await call("getWebhookInfo"))) throw new Error("verify_failed");
  return reason;
}

export default {
  async scheduled(event, env) {
    const ts = Math.floor(event.scheduledTime / 1000);
    let status, detail;
    try {
      detail = await checkWebhook(env);
      status = detail ? "restored" : "ok";
    } catch (error) {
      status = "error";
      detail = /^(config|invalid_info|verify_failed|(getWebhookInfo|setWebhook):(network|\d{3}))$/.test(error.message)
        ? error.message : "unexpected";
    }
    console.log(JSON.stringify({ event: "webhook_check", ts, status, detail }));
    await env.DB.batch([
      env.DB.prepare("INSERT OR REPLACE INTO webhook_checks (checked_at,status,detail) VALUES (?,?,?)")
        .bind(ts, status, detail),
      env.DB.prepare("DELETE FROM webhook_checks WHERE checked_at < ?").bind(ts - 30 * 86400),
    ]);
    if (status === "error") throw new Error("webhook_check:" + detail);
  },

  async fetch(request, env, ctx) {
    const url = new URL(request.url);

    if (request.method === "GET" && url.pathname === "/health") {
      return jsonResp({ ok: true });
    }

    if (request.method === "POST" && url.pathname === "/webhook") {
      const secret = request.headers.get("X-Telegram-Bot-Api-Secret-Token") || "";
      if (!env.WEBHOOK_SECRET || !timingSafeEqual(secret, env.WEBHOOK_SECRET)) {
        return jsonResp({ error: "unauthorized" }, 401);
      }
      let update;
      try {
        update = await request.json();
      } catch {
        return jsonResp({ error: "bad json" }, 400);
      }
      ctx.waitUntil(
        handleUpdate(env, update).catch((err) => console.error("handleUpdate error:", err))
      );
      return jsonResp({ ok: true });
    }

    const auth = request.headers.get("Authorization") || "";
    const token = auth.startsWith("Bearer ") ? auth.slice(7).trim() : "";
    if (!env.API_TOKEN || !timingSafeEqual(token, env.API_TOKEN)) {
      return jsonResp({ error: "unauthorized" }, 401);
    }

    if (request.method === "GET" && url.pathname === "/items") {
      const includeDone = ["1", "true", "yes"].includes(url.searchParams.get("all") || "");
      const kind = url.searchParams.get("kind");
      let q =
        "SELECT id, kind, text, author, chat_id, src_message_id, ts, status, note, source FROM items WHERE 1=1";
      const binds = [];
      if (!includeDone) q += " AND status!='done'";
      if (kind && KINDS[kind]) {
        q += " AND kind=?";
        binds.push(kind);
      }
      q += " ORDER BY id";
      const { results } = await env.DB.prepare(q).bind(...binds).all();
      const items = (results || []).map((r) => ({
        ...r,
        link: messageLink(r.chat_id, r.src_message_id),
      }));
      return jsonResp({ items });
    }

    if (request.method === "GET" && url.pathname === "/export") {
      const hours = Number((url.searchParams.get("hours") || "24").replace(",", "."));
      const chatRaw = url.searchParams.get("chat");
      const chatId = chatRaw ? Number(chatRaw) : null;
      if (!Number.isFinite(hours) || hours <= 0 || hours > 24 * 31 || (chatRaw && !Number.isInteger(chatId))) {
        return jsonResp({ error: "invalid query parameters" }, 400);
      }
      const sinceTs = Math.floor(Date.now() / 1000 - hours * 3600);
      let q = "SELECT chat_id, message_id, chat_title, user_name, ts, text FROM messages WHERE ts >= ?";
      const binds = [sinceTs];
      if (chatId !== null) {
        q += " AND chat_id = ?";
        binds.push(chatId);
      }
      q += " ORDER BY ts DESC LIMIT 2000";
      const { results } = await env.DB.prepare(q).bind(...binds).all();
      const rows = (results || []).reverse();
      let text = rows
        .map((r) => {
          const prefix = chatId === null ? `[${r.chat_title}] ` : "";
          return `${prefix}[${r.chat_id}/${r.message_id}] ${fmtDateTime(r.ts)} ${r.user_name}: ${r.text}`;
        })
        .join("\n");
      if (text.length > MAX_PROMPT_CHARS) {
        text = "...(начало обрезано)...\n" + text.slice(-MAX_PROMPT_CHARS);
      }
      if (url.searchParams.get("format") === "text") {
        return new Response(text, {
          status: 200,
          headers: { "Content-Type": "text/plain; charset=utf-8" },
        });
      }
      return jsonResp({ hours, count: rows.length, text });
    }

    // Ticket from a collected chat message, so nobody has to type /bug or /wish.
    if (request.method === "POST" && url.pathname === "/items") {
      const body = await readJson(request);
      const { chat_id, message_id, kind, text } = body || {};
      if (!Number.isInteger(chat_id) || !Number.isInteger(message_id) || !Object.hasOwn(KINDS, kind)) {
        return jsonResp({ error: "expected {chat_id, message_id, kind, text?}" }, 400);
      }
      const res = await createItem(env, chat_id, message_id, kind, String(text || "").trim());
      if (res.outcome === "missing") return jsonResp({ error: "message not found" }, 404);
      if (res.outcome === "conflict") return jsonResp({ error: "item already exists" }, 409);
      return jsonResp({ ok: true, id: res.id });
    }

    const statusMatch =
      request.method === "POST" && url.pathname.match(/^\/items\/(\d+)\/status$/);
    if (statusMatch) {
      const id = Number(statusMatch[1]);
      const body = await readJson(request);
      if (!body || typeof body !== "object") {
        return jsonResp({ error: "UTF-8 json object expected" }, 400);
      }
      const status = body.status;
      const note = String(body.note || "").trim();
      if (status !== "work" && status !== "done") {
        return jsonResp({ error: "status must be 'work' or 'done'" }, 400);
      }
      const res = await setStatus(env, id, status, note);
      if (res.outcome === "missing") return jsonResp({ error: "item not found" }, 404);
      if (res.outcome === "conflict")
        return jsonResp({ error: "item already at or past this status" }, 409);
      return jsonResp({ ok: true, id, status, announced: res.announced });
    }

    if (request.method === "POST" && url.pathname === "/items/done") {
      const body = await readJson(request);
      const list = body?.items;
      if (!Array.isArray(list) || !list.every((x) => Number.isInteger(x?.id) && x.id > 0)) {
        return jsonResp({ error: "expected {items: [{id, note}]}" }, 400);
      }
      const done = [];
      const skipped = [];
      for (const { id, note } of list) {
        const res = await updateStatus(env, id, "done", String(note || "").trim());
        if (res.outcome === "ok") done.push(res.item);
        else skipped.push(id);
      }
      const announced = await publishDone(env, done);
      return jsonResp({ ok: true, done: done.map((i) => i.id), skipped, announced });
    }

    // A free-text announcement (a release) to the group; no chat_id: the chat of the latest item.
    if (request.method === "POST" && url.pathname === "/announce") {
      const body = await readJson(request);
      const text = String(body?.text || "").trim();
      if (!text) return jsonResp({ error: "expected {text}" }, 400);
      let chatId = body.chat_id;
      if (chatId == null) {
        const row = await env.DB.prepare("SELECT chat_id FROM items WHERE CAST(chat_id AS TEXT) LIKE '-100%' ORDER BY id DESC LIMIT 1").first();
        chatId = row?.chat_id;
      }
      if (chatId == null) return jsonResp({ error: "no chat" }, 404);
      return jsonResp({ ok: await replyText(env, chatId, text) });
    }

    return jsonResp({ error: "not found" }, 404);
  },
};
