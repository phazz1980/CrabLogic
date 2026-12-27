// Smoke-test the shared help dialog in standalone CrabDashbord.
// Run with Node 22+ and Chrome (CHROME_BIN overrides the executable).
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');

const root = path.resolve(__dirname, '../crates/crab-web/src/dashbord');
const chromeBin = process.env.CHROME_BIN || (process.platform === 'win32'
  ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'google-chrome');
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'crab-widget-help-'));
const server = http.createServer((req, res) => {
  const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
  const relative = pathname === '/' ? 'index.html' : pathname.slice(1);
  const target = path.resolve(root, relative);
  if (!target.startsWith(root + path.sep) || !fs.existsSync(target)) {
    res.writeHead(404).end();
    return;
  }
  const contentType = target.endsWith('.html') ? 'text/html' : target.endsWith('.css') ? 'text/css' : 'application/javascript';
  res.setHeader('Content-Type', contentType + '; charset=utf-8');
  res.end(fs.readFileSync(target));
});

async function run() {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const chrome = spawn(chromeBin, [
    '--headless=new', '--disable-gpu', '--no-first-run', '--window-size=1250,800',
    '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'
  ], { windowsHide: true, stdio: 'ignore' });
  let ws;
  try {
    let port;
    for (let i = 0; i < 100; i++) {
      try {
        port = Number(fs.readFileSync(path.join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0]);
        if (port) break;
      } catch {}
      await wait(100);
    }
    assert.ok(port, 'Chrome started');
    const tabs = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json();
    ws = new WebSocket(tabs.find(t => t.type === 'page').webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
    let id = 0;
    const pending = new Map();
    ws.onmessage = e => {
      const m = JSON.parse(e.data);
      const p = pending.get(m.id);
      if (!p) return;
      pending.delete(m.id);
      if (m.error) p.reject(m.error); else p.resolve(m.result);
    };
    const call = (method, params = {}) => new Promise((resolve, reject) => {
      pending.set(++id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });
    const evaluate = async expression => {
      const r = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
      return r.result.value;
    };
    await call('Page.navigate', { url: 'http://127.0.0.1:' + server.address().port + '/?nostorage=1' });
    for (let i = 0; i < 60; i++) {
      try { if (await evaluate('!!window.CrabDash && !!window.CL.widgetHelp')) break; } catch {}
      await wait(100);
    }
    const types = await evaluate('Object.keys(CL.widgets)');
    assert.equal(types.length, 19);
    await evaluate(`CrabDash.loadPanel({
      title:"Widget help test", pages:["Main"], tags:[],
      widgets:Object.keys(CL.widgets).map((type,i)=>({
        id:"probe-"+type,type,page:0,card:0,placed:true,x:i%4*4,y:Math.floor(i/4)*4,
        w:4,h:3,props:CL.defaultProps(type),bind:{}
      }))
    })`);
    for (const type of types) {
      const info = await evaluate(`(()=>{
        const type=${JSON.stringify(type)}, dialog=document.getElementById('propsDlg'), pane=document.getElementById('propsHelp');
        CrabDash.openProps("probe-"+type);
        const body=document.getElementById('propsBody').getBoundingClientRect(), help=pane.getBoundingClientRect();
        return {open:dialog.open,inside:dialog.contains(pane),hidden:pane.hidden,type:pane.dataset.widgetType,
          title:pane.querySelector("h3")?.textContent,expected:CL.widgets[type].title,radius:getComputedStyle(dialog).borderRadius,
          right:help.left>=body.right-1,example:pane.textContent.includes("Пример")};
      })()`);
      assert.ok(info.open && info.inside && !info.hidden && info.right && info.example, type);
      assert.equal(info.type, type);
      assert.equal(info.title, info.expected);
      assert.equal(info.radius, '4px');
      await evaluate("document.getElementById('propsDlg').close()");
      await wait(40);
      assert.ok(await evaluate("document.getElementById('propsHelp').hidden"));
    }
    console.log('Standalone Dashboard: all 19 help dialogs, 4px radius and closing passed.');
    await call('Browser.close').catch(() => {});
  } finally {
    ws?.close(); chrome.kill(); server.close();
  }
}
run().catch(e => { console.error(e); process.exitCode = 1; server.close(); });
