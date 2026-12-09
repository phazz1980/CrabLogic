"use strict";
// Shared by the web page designer (designer.html) and the display designer (screens.html).
// A page defines `render()` (redraws everything from `schema`) and calls `startPolling()`.
const $ = (id) => document.getElementById(id);
const COLOR_PARAMS = ["color", "back", "bg"];
let types = {}, schema = null, selected = null;
let dragging = false;   // a pointer or HTML drag is in progress: the background refresh must not redraw
let epoch = 0, lastSchema = "", pointerDown = false;
document.addEventListener("pointerdown", () => { pointerDown = true; }, true);
document.addEventListener("pointerup", () => { pointerDown = false; }, true);
document.addEventListener("pointercancel", () => { pointerDown = false; }, true);

// Connection indicator in the header: the page talks to the local `crablogic-web` server, which
// ends with the editor; a lost link means the edits are no longer saved.
let linkOk = null;
function setLink(ok) {
  if (ok === linkOk) return;
  linkOk = ok;
  let el = document.getElementById("link");
  if (!el) {
    el = document.createElement("span");
    el.id = "link";
    const head = document.querySelector("header");
    if (!head) return;
    head.appendChild(el);
  }
  el.className = ok ? "ok" : "lost";
  el.textContent = ok ? "● Связь с сервером есть" : "● Нет связи с сервером: изменения не сохраняются, откройте конструктор из редактора заново";
}
async function api(name, args = {}) {
  let r;
  try {
    r = await fetch("/api/" + name, {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(args),
    });
  } catch (e) {
    setLink(false);
    throw e;
  }
  setLink(true);
  const j = await r.json();
  if (!j.ok) throw new Error(j.error);
  return j.result;
}
function say(text, err) {
  const s = $("status");
  s.textContent = "";
  const span = document.createElement("span");
  if (err) span.className = "err";
  span.textContent = text;
  s.appendChild(span);
}
async function act(fn) {
  try { await fn(); } catch (e) { say(e.message, true); }
  await reload();
}
async function reload() {
  await freshSchema();
  render();
}
// the schema as the server has it now (ids and orders are chosen from it, not from a stale copy)
async function freshSchema() {
  epoch++;
  schema = await api("get_schema");
  lastSchema = JSON.stringify(schema);
}

const blocksOf = () => (schema && schema.logic.block) || [];
const val = (b, p) => (b[p.name] !== undefined && b[p.name] !== null ? b[p.name] : p.default);
const num = (v, d) => (typeof v === "number" ? v : d);
// Param of a block; a param left at its default is absent from the block, so the type's default is used.
function bp(b, name, d) {
  if (b[name] !== undefined && b[name] !== null) return b[name];
  const p = (types[b.type]?.params || []).find((x) => x.name === name);
  return p && p.default !== undefined && p.default !== null ? p.default : d;
}
function uniqueId(base) {
  const used = new Set(blocksOf().map((b) => b.id));
  let n = 1, id = base;
  while (used.has(id)) id = base + ++n;
  return id;
}
// Loads the library block types the page needs: `filters` are name filters, `accept(t)` keeps a type.
async function loadTypes(filters, accept) {
  for (const f of filters) {
    for (const t of await api("list_block_types", { filter: f })) if (accept(t)) types[t.type] = t;
  }
}

// ---- widget palette (left edge): click adds, drag onto the canvas adds at the drop point ----
const PALETTE_MIME = "application/x-crab-widget";
const GLYPHS = {
  button: "▶", chart: "∿", clock: "◷", gauge: "◔", icon: "★", image: "▣", input: "⌨", label: "T", led: "●",
  net: "⇄", shape: "◆", slider: "⇔", switch: "⏻", tank: "▥", text: "Aa", text_input: "✎", value: "12",
  disp_text: "Aa", disp_value: "12", disp_bar: "▰", disp_led: "●", disp_icon: "★", disp_string: "Abc", item: "≡", submenu: "☰",
};
// Inside the editor (`?embed`) the palette and the settings live in the editor's panels: the page
// tells the editor its palette (`crab-palette`) and gets `crab-designer` messages back.
const EMBED = new URLSearchParams(location.search).has("embed");
if (EMBED) document.documentElement.classList.add("embed");
function toEditor(message) {
  if (EMBED && window.parent !== window) window.parent.postMessage(message, "*");
}
// Keys typed inside the frame do not reach the editor's window: undo and redo are passed on to it.
if (EMBED) document.addEventListener("keydown", (ev) => {
  if (!(ev.ctrlKey || ev.metaKey) || ev.altKey || ev.target.closest?.("input, select, textarea")) return;
  if (ev.code !== "KeyZ" && ev.code !== "KeyY") return;
  ev.preventDefault();
  toEditor({ type: "crab-key", code: ev.code, shift: ev.shiftKey });
});
function closeMenu() {
  document.querySelector(".menu")?.remove();
}
// A small menu at (x, y): items are [text, action, disabled] or "-" for a line.
function showMenu(x, y, items) {
  closeMenu();
  const m = document.createElement("div");
  m.className = "menu";
  m.setAttribute("role", "menu");
  for (const it of items) {
    if (it === "-") { m.appendChild(document.createElement("hr")); continue; }
    const [text, run, disabled] = it;
    const b = document.createElement("button");
    b.textContent = text;
    b.disabled = !!disabled;
    b.onclick = () => { closeMenu(); run(); };
    m.appendChild(b);
  }
  document.body.appendChild(m);
  const r = m.getBoundingClientRect();
  m.style.left = Math.min(x, innerWidth - r.width - 4) + "px";
  m.style.top = Math.min(y, innerHeight - r.height - 4) + "px";
}
document.addEventListener("pointerdown", (ev) => { if (!ev.target.closest(".menu")) closeMenu(); }, true);
document.addEventListener("keydown", (ev) => { if (ev.key === "Escape") closeMenu(); }, true);
// items: [{ key, name }]; onAdd(key) is called on a click. Rebuilt only when the item list changes.
function buildPalette(items, onAdd, title) {
  const el = $("palette");
  el.hidden = !items.length;
  const sig = JSON.stringify([title, items]);
  if (el.dataset.sig === sig) return;
  el.dataset.sig = sig;
  toEditor({ type: "crab-palette", title, items });
  el.textContent = "";
  const h = document.createElement("h2");
  h.textContent = title;
  el.appendChild(h);
  for (const it of items) {
    const btn = document.createElement("button");
    btn.className = "pw";
    btn.draggable = true;
    btn.title = `Добавить: ${it.name}. Щелчок — на свободное место, перетаскивание — в нужную точку.`;
    const g = document.createElement("i");
    g.textContent = GLYPHS[it.key.replace(/^web_/, "")] || "▫";
    btn.append(g, document.createTextNode(it.name));
    btn.onclick = () => onAdd(it.key);
    btn.ondragstart = (ev) => { ev.dataTransfer.setData(PALETTE_MIME, it.key); dragging = true; };
    btn.ondragend = () => { dragging = false; };
    el.appendChild(btn);
  }
}
// Drop targets, for drops the editor catches over the frame (a drag between two documents does
// not reach the frame): {type: "crab-designer", drop: {text, x, y}}, x/y in the frame's pixels.
const dropTargets = [];
window.addEventListener("message", (ev) => {
  const drop = ev.data && ev.data.type === "crab-designer" && ev.data.drop;
  if (ev.source !== window.parent || ev.source === window || !drop || typeof drop.text !== "string") return;
  const fake = { clientX: drop.x, clientY: drop.y, dataTransfer: { getData: (t) => (t === "text/plain" ? drop.text : "") } };
  for (const t of dropTargets) {
    const r = t.el.getBoundingClientRect();
    if (!r.width || drop.x < r.left || drop.x > r.right || drop.y < r.top || drop.y > r.bottom) continue;
    if (drop.text.startsWith("type:")) t.onDrop(drop.text.slice(5), fake);
    else if (t.other) t.other(fake);
    return;
  }
});
// Makes `el` accept palette drops: onDrop(key, ev). Other drags (by `text/plain`) go to `other(ev)` if given.
function acceptDrops(el, onDrop, other) {
  dropTargets.push({ el, onDrop, other });
  const kinds = (ev) => [...(ev.dataTransfer?.types || [])];
  el.addEventListener("dragover", (ev) => {
    if (kinds(ev).includes(PALETTE_MIME) || (EMBED || other) && kinds(ev).includes("text/plain")) {
      ev.preventDefault();
      el.classList.add("drop");
    }
  });
  el.addEventListener("dragleave", () => el.classList.remove("drop"));
  el.addEventListener("drop", (ev) => {
    el.classList.remove("drop");
    dragging = false;
    // The editor's panels drag plain text `type:<key>` (a palette item of another page).
    const text = ev.dataTransfer.getData("text/plain");
    const key = ev.dataTransfer.getData(PALETTE_MIME) || (text.startsWith("type:") ? text.slice(5) : "");
    if (key) { ev.preventDefault(); onDrop(key, ev); } else if (other) { ev.preventDefault(); other(ev); }
  });
}

// ---- properties form helpers ----
// Mirrors `SignalType::can_feed` in crab-core: which output type may feed which input type.
function canFeed(from, to) {
  if (from === "any") return false;
  if (to === "any" || to === "same" || from === "same") return true;
  const num = ["int", "float", "number"];
  if (to === "number") return num.includes(from);
  if (from === "number") return to === "int" || to === "float";
  if (from === "int" && to === "float") return true;
  return from === to;
}
// A port in a list: the name of the block first, then what the block is.
function refLabel(ref) {
  const id = ref.split(".")[0], title = (schema.view || {})[id]?.title;
  return title && title !== id ? `${ref} — ${title}` : ref;
}
// Options of a port list, grouped by the board of the block.
function addPorts(sel, refs) {
  const boards = new Map();
  for (const ref of refs) {
    const board = (schema.view || {})[ref.split(".")[0]]?.board || "Без платы";
    if (!boards.has(board)) boards.set(board, []);
    boards.get(board).push(ref);
  }
  for (const board of [...boards.keys()].sort((a, b) => a.localeCompare(b, "ru", { numeric: true }))) {
    const group = document.createElement("optgroup");
    group.label = board;
    for (const ref of boards.get(board)) group.appendChild(new Option(refLabel(ref), ref));
    sel.appendChild(group);
  }
}
// Variables with no block of the kind (`var_get` reads, `var_set` writes) on the sheets yet:
// choosing one puts the block there (`fromList`).
function addVariables(sel, kind, fits) {
  // As `VarType::signal`: every integer type is one `int` signal.
  const signal = (t) => (t === "bool" ? "bool" : t === "float" || t === "double" ? "float" : t === "String" ? "string" : "int");
  const there = new Set(blocksOf().filter((x) => x.type === kind).map((x) => x.var));
  const spare = (schema.logic.var || []).filter((v) => !there.has(v.name) && fits(signal(v.type)));
  if (!spare.length) return;
  const group = document.createElement("optgroup");
  group.label = "Переменные";
  for (const v of spare) group.appendChild(new Option(v.name, `var:${v.name}`));
  sel.appendChild(group);
}
// The port chosen in a list; a variable gets its block first.
async function fromList(value, write) {
  if (!value.startsWith("var:")) return value;
  const made = await api("add_variable_block", { var: value.slice(4), write });
  return `${made.id}.${write ? "in" : "out"}`;
}
function sources(inputType) {
  // all block outputs of a compatible type (the schema view lists the active ports)
  const out = [];
  for (const [id, v] of Object.entries(schema.view || {})) {
    for (const o of v.outputs || []) {
      if (canFeed(o.type, inputType)) out.push(`${id}.${o.name}`);
    }
  }
  return out;
}

function bindingsSection(el, b) {
  // bindings: inputs take a source from the schema, outputs show where they go
  const view = (schema.view || {})[b.id] || { inputs: [], outputs: [] };
  if (view.inputs.length) {
    const h2 = document.createElement("h2");
    h2.textContent = "Источник сигнала";
    el.appendChild(h2);
    for (const inp of view.inputs) {
      const cur = ((schema.logic.link || []).find((l) => l.to === `${b.id}.${inp.name}`) || {}).from || "";
      const sel = document.createElement("select");
      sel.appendChild(new Option("— не подключено —", ""));
      const from = sources(inp.type);
      addPorts(sel, from);
      addVariables(sel, "var_get", (t) => canFeed(t, inp.type));
      if (cur && ![...sel.options].some((o) => o.value === cur)) sel.appendChild(new Option(refLabel(cur), cur));
      sel.value = cur;
      sel.onchange = () => act(async () => {
        if (!sel.value) await api("disconnect", { to: `${b.id}.${inp.name}` });
        else await api("connect", { from: await fromList(sel.value, false), to: `${b.id}.${inp.name}` });
      });
      const lab = document.createElement("label");
      lab.className = "f";
      lab.textContent = `Вход «${inp.label || inp.name}» (${inp.type})`;
      el.append(lab, sel);
    }
  }
  if (view.outputs.length) {
    const h2 = document.createElement("h2");
    h2.textContent = "Куда идёт сигнал";
    el.appendChild(h2);
    const links = schema.logic.link || [];
    for (const o of view.outputs) {
      const from = `${b.id}.${o.name}`;
      const to = links.filter((l) => l.from === from).map((l) => l.to);
      const cur = to[0] || "";
      // An input takes one source: inputs fed by something else are not offered.
      const sel = document.createElement("select");
      sel.appendChild(new Option("— никуда —", ""));
      const targets = [];
      for (const [id, v] of Object.entries(schema.view || {})) {
        if (id === b.id) continue;
        for (const inp of v.inputs || []) {
          const dst = `${id}.${inp.name}`;
          if (canFeed(o.type, inp.type) && (dst === cur || !links.some((l) => l.to === dst))) {
            targets.push(dst);
          }
        }
      }
      addPorts(sel, targets);
      addVariables(sel, "var_set", (t) => canFeed(o.type, t));
      if (cur && ![...sel.options].some((op) => op.value === cur)) sel.appendChild(new Option(refLabel(cur), cur));
      sel.value = cur;
      sel.onchange = () => act(async () => {
        if (cur) await api("disconnect", { to: cur });
        if (sel.value) await api("connect", { from, to: await fromList(sel.value, true) });
      });
      const lab = document.createElement("label");
      lab.className = "f";
      lab.textContent = `Выход «${o.label || o.name}» (${o.type})`;
      el.append(lab, sel);
      if (to.length > 1) {
        const p = document.createElement("div");
        p.className = "hint";
        p.textContent = `Ещё: ${to.slice(1).map(refLabel).join(", ")}`;
        el.appendChild(p);
      }
    }
  }
}

function paramField(b, p) {
  const wrap = document.createElement("div");
  const lab = document.createElement("label");
  lab.className = "f";
  lab.textContent = p.label || p.name;
  lab.title = p.description || "";
  const v = val(b, p);
  let inp;
  if (p.kind === "bool") {
    inp = document.createElement("input");
    inp.type = "checkbox";
    inp.checked = !!v;
    inp.onchange = () => set(b, p.name, inp.checked);
  } else if (p.choices && p.choices.length) {
    inp = document.createElement("select");
    for (const c of p.choices) inp.appendChild(new Option(c.label, c.value));
    inp.value = v;
    const numeric = typeof p.choices[0].value === "number";
    inp.onchange = () => set(b, p.name, numeric ? Number(inp.value) : inp.value);
  } else if (COLOR_PARAMS.includes(p.name)) {
    // a colour is a CSS string; empty means "default", the picker is a shortcut
    inp = document.createElement("div");
    inp.className = "row";
    const txt = document.createElement("input");
    const pick = document.createElement("input");
    pick.type = "color";
    pick.style.width = "44px";
    txt.value = v || "";
    if (/^#[0-9a-f]{6}$/i.test(txt.value)) pick.value = txt.value;
    txt.oninput = () => { txt.value = txt.value.replace(/[^0-9a-zA-Z#]/g, ""); };
    txt.onchange = () => set(b, p.name, txt.value.trim());
    pick.onchange = () => set(b, p.name, pick.value);
    inp.append(txt, pick);
  } else {
    inp = document.createElement("input");
    inp.type = p.kind === "string" ? "text" : "number";
    if (p.kind === "float") inp.step = "any";
    inp.value = v === null || v === undefined ? "" : v;
    inp.onchange = () => {
      if (p.kind === "string") return set(b, p.name, inp.value);
      const n = Number(inp.value);
      set(b, p.name, p.kind === "int" ? Math.round(n) : n);
    };
  }
  wrap.append(lab, inp);
  return wrap;
}
function set(b, name, value) {
  return act(async () => { await api("set_params", { id: b.id, params: { [name]: value } }); });
}

// The editor may change blocks too: pick up its changes. Never while the user drags or edits a field.
function startPolling() {
  setInterval(async () => {
    // not while a field of the side panel or of a properties window is being edited
    if (document.hidden || dragging || pointerDown || document.activeElement?.closest?.("#side, .dlg")) return;
    try {
      const seen = epoch;
      const next = await api("get_schema");
      if (seen !== epoch || dragging || pointerDown) return;   // an edit happened meanwhile: this copy is stale
      const text = JSON.stringify(next);
      if (text !== lastSchema) { lastSchema = text; schema = next; render(); }
    } catch (e) { /* the server may be busy; try again */ }
  }, 2000);
  // keeps the server alive while the page is open
  const ping = () => fetch("/ping").then(() => setLink(true), () => setLink(false));
  ping();
  setInterval(ping, 5000);
}
