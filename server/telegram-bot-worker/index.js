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
  for (let i = 0; i < text.length; i += TG_LIMIT) {
    const payload = { chat_id: chatId, text: text.slice(i, i + TG_LIMIT) };
    if (replyToId && i === 0) {
      payload.reply_parameters = { message_id: replyToId, allow_sending_without_reply: true };
    }
    await tgCall(env, "sendMessage", payload);
  }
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

async function announce(env, item, newStatus, note) {
  if (item.chat_id == null) return false;
  const head = (item.text || "").trim().split(/\r?\n/)[0].slice(0, 200);
  const isBug = item.kind === "bug";
  let msg =
    newStatus === "work"
      ? isBug
        ? `🛠 Баг #${item.id} взят в работу: ${head}`
        : `🛠 Пожелание #${item.id} в работе: ${head}`
      : isBug
        ? `✅ Баг #${item.id} исправлен: ${head}`
        : `✨ Пожелание #${item.id} реализовано: ${head}`;
  if (note) msg += `\nОтчёт: ${note}`;
  const payload = { chat_id: item.chat_id, text: msg };
  if (newStatus === "work") {
    payload.disable_notification = true;
  }
  if (item.src_message_id) {
    payload.reply_parameters = { message_id: item.src_message_id, allow_sending_without_reply: true };
  }
  return tgCall(env, "sendMessage", payload);
}

async function setStatus(env, id, newStatus, note) {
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
  let announced = false;
  try {
    announced = await announce(env, item, newStatus, note);
  } catch (e) {
    console.error(`announce failed: ${e}`);
  }
  const head = (item.text || "").trim().split(/\r?\n/)[0].slice(0, 200);
  const isBug = item.kind === "bug";
  let message =
    newStatus === "work"
      ? isBug
        ? `🛠 Баг #${id} взят в работу: ${head}`
        : `🛠 Пожелание #${id} в работе: ${head}`
      : isBug
        ? `✅ Баг #${id} исправлен: ${head}`
        : `✨ Пожелание #${id} реализовано: ${head}`;
  if (note) message += `\nОтчёт: ${note}`;
  return { outcome: "ok", message, announced };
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

async function handleUpdate(env, update) {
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

  const cmdMatch = rawText.match(/^\/([a-zA-Z0-9_]+)(?:@\w+)?(?:\s+([\s\S]*))?$/);
  if (cmdMatch) {
    const cmd = cmdMatch[1].toLowerCase();
    const argStr = (cmdMatch[2] || "").trim();

    if (cmd === "id") {
      await replyText(env, chatId, `chat_id: ${chatId}\nuser_id: ${userId ?? "?"}`, m.message_id);
      return;
    }

    if (cmd === "bug" || cmd === "wish") {
      if (!chatOk) return;
      let text = argStr;
      let src = m.message_id;
      if (m.reply_to_message) {
        src = m.reply_to_message.message_id;
        const quoted =
          (m.quote && m.quote.text) ||
          m.reply_to_message.text ||
          m.reply_to_message.caption ||
          "";
        text = text ? `${text}\n> ${quoted}`.trim() : quoted;
      }
      if (!text) {
        await replyText(
          env,
          chatId,
          `Напишите текст после команды или ответьте командой на сообщение: /${cmd} текст`,
          m.message_id
        );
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

    if (cmd === "done" && !argStr) {
      if (!staffOk) return;
      await sendList(env, chatId, m.message_id, "done");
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
        await replyText(
          env,
          chatId,
          `Использование: /${cmd} номер [отчёт: что сделано, версия]`,
          m.message_id
        );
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
  if (m.chat.type === "private" || (m.from && m.from.is_bot) || !chatOk) return;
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
}

export default {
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
      let q = "SELECT chat_title, user_name, ts, text FROM messages WHERE ts >= ?";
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
          return `${prefix}${fmtDateTime(r.ts)} ${r.user_name}: ${r.text}`;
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

    const statusMatch =
      request.method === "POST" && url.pathname.match(/^\/items\/(\d+)\/status$/);
    if (statusMatch) {
      const id = Number(statusMatch[1]);
      let body;
      try {
        body = await request.json();
      } catch {
        return jsonResp({ error: "invalid json" }, 400);
      }
      if (!body || typeof body !== "object") {
        return jsonResp({ error: "json object expected" }, 400);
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
      return jsonResp({ ok: true, id, status, message: res.message, announced: res.announced });
    }

    return jsonResp({ error: "not found" }, 404);
  },
};
