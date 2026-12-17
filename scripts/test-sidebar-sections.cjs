// Smoke test for the actual production editor UI, with synthetic project/API and iframe fixtures.
// Usage: node scripts/test-sidebar-sections.cjs [ui/dist]. Set CHROME_BIN if Chrome is not on PATH.
const assert = require("node:assert/strict");
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const { spawn } = require("node:child_process");

const dist = path.resolve(process.argv[2] || path.join(__dirname, "../ui/dist"));
const chromeBin = process.env.CHROME_BIN || (process.platform === "win32"
  ? ["C:/Program Files/Google/Chrome/Application/chrome.exe", "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe"].find(fs.existsSync)
  : "google-chrome");
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let project = "first";
let revisionReads = 0;
const status = () => ({
  path: "/synthetic/" + project + ".crab", name: project, dirty: false, can_undo: false,
  can_redo: false, blocks_count: 0, errors_count: 0, version: "test",
});
const tree = () => ({
  name: project, board: "esp32:esp32:esp32", board_name: "ESP32 DevKit",
  network: { services: [{ id: "ui", kind: "web_ui", title: "Web", on: true }], topics: [] },
  sheets: [], expanders: [], panel_devices: [], project_blocks: [], arrays: [], structs: [],
  inputs: [], outputs: [], variables: [], modbus: [], radio: [],
  displays: [{ kind: "lcd", caption: "Probe LCD", displays: [] }],
  uart: { ports: [], reads: [], sends: [], can_add_read: false },
  i2c: { set: false, sda: -1, scl: -1, users: [], pins: [] },
});
const library = {
  builtin: [{ group: "Probe built-in", items: [{ type: "const", name: "Const", description: "" }] }],
  user: { folders: [{ path: "Probe user" }, { path: "Probe user/Probe nested" }], blocks: [] },
};
const boot = `<script>
window.__CRAB_SERVER_MODE__=true;
const NativeWebSocket=window.WebSocket;
window.WebSocket=class extends EventTarget {
  constructor(url) {
    super();
    if (!url.endsWith("/demo/ws")) return new NativeWebSocket(url);
    window.projectChanged=()=>this.onmessage?.({data:JSON.stringify({event:"project-changed"})});
  }
  close() {}
};
</script>`;
const designer = (screens) => `<meta charset="utf-8"><script>
const frameDocument=new URLSearchParams(location.search).get("frameDocument");
parent.postMessage({type:"crab-view-ready",frameDocument,schema:{widgets:[]},panel:{}}, "*");
${screens ? 'parent.postMessage({type:"crab-palette",title:"Probe screen palette",items:[{key:"label",name:"Label"}]}, "*");' : ""}
window.addEventListener("message", e => {
  if (e.data.flushSave !== undefined) parent.postMessage({type:"crab-web-saved",id:e.data.flushSave,ok:true}, "*");
});
</script>`;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2" };
const server = http.createServer((req, res) => {
  const pathname = new URL(req.url, "http://localhost").pathname;
  const json = (value) => {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify(value ?? null));
  };
  if (pathname === "/designer" || pathname === "/screens") {
    res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" });
    res.end(designer(pathname === "/screens"));
  } else if (pathname === "/demo/api/upload-project" && req.method === "POST") {
    req.resume();
    req.on("end", () => {
      project = "second";
      json(status());
    });
  } else if (pathname.startsWith("/demo/api/cmd/")) {
    const cmd = pathname.split("/").at(-1);
    if (cmd === "project_tree") revisionReads += 1;
    json({
      status: status(), project_tree: tree(), library_view: library, get_schema: { blocks: [] },
      library: [], logic_view: { sheets: [], blocks: [], links: [], page_refs: [], routes: [], order_links: [] },
      widget_choices: [], editor_settings: { autosave_minutes: 0 },
      panel_sheets: [], check: { errors: [], warnings: [] },
    }[cmd]);
  } else {
    const file = path.join(dist, pathname === "/" ? "index.html" : pathname);
    try {
      const content = fs.readFileSync(file);
      res.writeHead(200, { "Content-Type": types[path.extname(file)] || "application/octet-stream" });
      res.end(pathname === "/" ? content.toString("utf8").replace("<head>", "<head>" + boot) : content);
    } catch {
      res.writeHead(404).end();
    }
  }
});

async function run() {
  if (!chromeBin) throw new Error("Chrome not found; set CHROME_BIN");
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "crab-sidebar-test-"));
  const chrome = spawn(chromeBin, [
    "--headless=new", "--disable-gpu", "--no-first-run", "--disable-background-networking",
    "--remote-debugging-port=0", "--user-data-dir=" + profile, "about:blank",
  ], { windowsHide: true, stdio: "ignore" });
  let ws;
  let chromeError;
  chrome.on("error", (error) => { chromeError = error; });
  try {
    let tabs;
    for (let i = 0; i < 80 && !tabs; i++) {
      if (chromeError) throw chromeError;
      try {
        const port = fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split(/\r?\n/)[0];
        tabs = await fetch("http://127.0.0.1:" + port + "/json/list").then((r) => r.json());
      } catch { await wait(75); }
    }
    assert.ok(tabs?.length, "start headless Chrome");
    ws = new WebSocket(tabs.find((t) => t.type === "page").webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
    const pending = new Map();
    let id = 0;
    ws.onmessage = (event) => {
      const reply = JSON.parse(event.data);
      pending.get(reply.id)?.(reply);
      pending.delete(reply.id);
    };
    const send = (method, params) => new Promise((resolve, reject) => {
      const seq = ++id;
      pending.set(seq, (reply) => reply.error ? reject(new Error(reply.error.message)) : resolve(reply.result));
      ws.send(JSON.stringify({ id: seq, method, params }));
    });
    const evaluate = async (expression) => {
      const reply = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description || reply.exceptionDetails.text);
      return reply.result.value;
    };
    const until = async (title, cond) => {
      for (let i = 0; i < 50; i++) {
        if (await cond()) return;
        await wait(50);
      }
      throw new Error(title + "\n" + await evaluate("document.body.innerText.slice(0, 1000)"));
    };
    const nav = (label) => `[...document.querySelectorAll('nav button')].find(b=>b.getAttribute('aria-label')===${JSON.stringify(label)})`;
    const section = (side, label) => `[...document.querySelectorAll('aside')[${side}]?.querySelectorAll('button[aria-expanded]')||[]].find(b=>b.textContent.trim().startsWith(${JSON.stringify(label)}))`;
    const click = (selector) => evaluate(`(${selector}).click()`);
    const clickTab = async (label) => {
      const selector = `[...document.querySelectorAll('aside')[1].querySelectorAll('[role="tab"]')].find(b=>b.textContent.trim()===${JSON.stringify(label)})`;
      const { x, y } = await evaluate(`(() => {
        const r = (${selector}).getBoundingClientRect();
        return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
      })()`);
      await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
      await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
    };
    const goto = async (mode) => {
      await click(nav(mode));
      await until("switch to " + mode, () => evaluate(`(${nav(mode)})?.getAttribute('aria-current')==='page'`));
    };
    const isOpen = (selector) => evaluate(`(${selector})?.getAttribute('aria-expanded')`);
    const state = async (selector, open, title) => {
      await until("section selectable: " + title, () => evaluate(`Boolean(${selector})`));
      assert.equal(await isOpen(selector), String(open), title);
    };
    const set = async (selector, open, title) => {
      await state(selector, !open, title + " initial");
      await click(selector);
      await state(selector, open, title);
    };
    const tags = section(0, "Теги");
    const inputs = section(0, "Входы");
    const blocks = section(1, "Probe built-in");
    const userFolder = section(1, "Probe user");
    const userNested = section(1, "Probe nested");
    const web = section(0, "Веб-страница");
    const widgets = section(1, "Виджеты");
    const displays = section(0, "Дисплеи");
    const lcd = section(0, "Probe LCD");
    const palette = section(1, "Probe screen palette");

    await send("Page.navigate", { url: "http://127.0.0.1:" + server.address().port + "/" });
    await until("logic UI boot", () => evaluate(`Boolean(${nav("Веб")})`));
    await set(tags, true, "Logic, left");
    await set(inputs, true, "Logic, nested inputs");
    await set(blocks, true, "Logic, right builtin");
    await click(tags);
    await click(tags);
    const reads = revisionReads;
    await evaluate("window.projectChanged()");
    await until("ordinary project revision", () => revisionReads > reads);
    await state(tags, true, "ordinary revision preserves left");
    await state(blocks, true, "ordinary revision preserves right");

    await clickTab("Пользовательские");
    await set(userFolder, true, "Logic, right user folder");
    await set(userNested, true, "Logic, right nested user folder");
    await clickTab("Встроенные");

    await goto("Веб");
    await set(web, true, "Web, left");
    await set(widgets, false, "Web, right");
    await goto("Дисплеи");
    await set(displays, true, "Displays, left");
    await set(lcd, true, "Displays, nested LCD");
    await set(palette, false, "Displays, right");

    await goto("Веб");
    await until("Web sections mounted again", async () => (await isOpen(web)) && (await isOpen(widgets)));
    assert.deepEqual([await isOpen(web), await isOpen(widgets)], ["true", "false"], "Web sections restored on both sides after Displays");

    await goto("Логика");
    await state(tags, true, "Logic, left restored after Web");
    await state(inputs, true, "Logic, nested restored after closing parent and switching modes");
    await state(blocks, true, "Logic, right restored after Web");
    await clickTab("Пользовательские");
    await state(userFolder, true, "Logic, user folder restored after Web");
    await state(userNested, true, "Logic, nested user folder restored after Web");
    await clickTab("Встроенные");
    await goto("Дисплеи");
    await state(displays, true, "Displays, left restored after Logic");
    await state(lcd, true, "Displays, nested LCD restored after Logic");
    await state(palette, false, "Displays, right restored after Logic");

    await click("document.querySelector('button[aria-label=\"Свернуть всё меню\"]')");
    await state(displays, false, "Collapse all clears the current mode");
    await state(palette, false, "Collapse all leaves the other sidebar alone");
    await goto("Логика");
    await state(tags, false, "Collapse all also clears other left modes");
    await state(blocks, true, "Collapse all leaves right library alone");
    await set(tags, true, "Logic before project switch");
    await state(inputs, false, "Collapse all clears nested sections");

    await evaluate(`(() => {
      const input = document.querySelector('input[type="file"][accept=".crab"]');
      const transfer = new DataTransfer();
      transfer.items.add(new File(["synthetic"], "second.crab"));
      input.files = transfer.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await until("second project entered", () => evaluate("document.querySelector('aside')?.textContent.includes('second')"));
    await state(tags, false, "New project does not inherit left");
    await state(blocks, false, "New project does not inherit right library");
    await clickTab("Пользовательские");
    await state(userFolder, false, "New project does not inherit right user folders");
    await clickTab("Встроенные");
    await goto("Веб");
    await state(web, false, "New project does not inherit Web left");
    await state(widgets, true, "New project does not inherit Web right");
    await goto("Дисплеи");
    await state(displays, false, "New project does not inherit Displays left");
    await state(palette, true, "New project does not inherit Displays right");
    console.log("Sidebar sections: Logic/Web/Displays both sides, nested sections, revision, collapse all, new project passed.");
  } finally {
    ws?.close();
    chrome.kill();
    server.close();
  }
}

run().catch((error) => { console.error(error); server.close(); process.exitCode = 1; });
