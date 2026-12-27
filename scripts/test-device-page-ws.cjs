const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(require.resolve('../crates/crab-blocks/src/esp32_page.js'), 'utf8');

async function session() {
  let socket, write, visibility, reloads = 0, alerts = 0;
  const timers = new Set();
  const sent = [], requests = [], root = {}, updates = [];
  const location = { protocol: 'http:', host: 'board.local', reload() { reloads++; } };
  const document = { getElementById: () => root, addEventListener(_, f) { visibility = f; } };
  class WebSocket {
    constructor() { socket = this; }
    send(msg) { sent.push(msg); }
    close() { this.onclose(); }
    receive(msg) { this.onmessage({ data: JSON.stringify(msg) }); }
  }
  class Panel {
    setEventStreams(trends, logs) {
      assert.deepEqual(Object.keys(trends), []);
      assert.deepEqual(Object.keys(logs), []);
    }
    onWrite(f) { write = f; }
    update(v) { updates.push(v); }
  }
  const model = { version: 1, system: false, widgets: [{ i: 0, id: 'w', type: 'button' }], tags: [] };
  async function fetch(url) {
    requests.push(url);
    if (url.startsWith('/ui/state')) return new Promise(() => {});
    return { ok: true, headers: { get: () => '9007199254740993' }, json: async () => model };
  }
  vm.runInNewContext(source, {
    window: { location, CL: { Panel, migrate: x => x }, alert() { alerts++; } },
    document, location, WebSocket, fetch, URLSearchParams, AbortController, performance,
    setTimeout(fn, delay) {
      const timer = { fn, delay };
      timers.add(timer);
      return timer;
    },
    clearTimeout(timer) { timers.delete(timer); }, setInterval() {},
  });
  await new Promise(resolve => setImmediate(resolve));
  socket.onopen();
  socket.receive({ ev: { _model: '9007199254740993', 0: 0 } });
  assert.equal(updates[0].w, false);
  return { get socket() { return socket; }, sent,
    fire(delay) {
      for (const t of [...timers]) if (t.delay === delay && timers.delete(t)) t.fn();
    }, requests, root, reloads: () => reloads, alerts: () => alerts,
    write: value => write({ widget: 'w', tag: 'w', value }),
    hide() { document.hidden = true; visibility(); } };
}

(async () => {
  const a = await session();
  a.write(true);
  a.write(false);
  assert.deepEqual(a.sent, ['1 /ui/set?i=0&v=1&model=9007199254740993']);
  a.hide();
  assert.equal(a.requests.filter(x => x.includes('/ui/set?i=0&v=0&model=')).length, 1);
  const b = await session();
  b.write(true);
  b.write(false);
  b.socket.receive({ id: 1, s: 409 });
  b.write(true);
  assert.equal(b.reloads(), 1);
  assert.equal(b.root.inert, true);
  assert.equal(b.sent.length, 1);
  assert.ok(!b.requests.some(x => x.startsWith('/ui/set')));
  const c = await session();
  c.write('я'.repeat(65));
  assert.equal(c.alerts(), 1);
  c.write('я'.repeat(64));
  assert.ok(c.sent[0].length <= 512);
  c.socket.receive({ ev: { _model: '9007199254740994', 0: 1 } });
  assert.equal(c.reloads(), 1);
  const d = await session();
  d.write(true);
  d.fire(3000);
  assert.equal(d.sent.length, 1, 'unknown write is never replayed');
  assert.ok(!d.requests.some(x => x.startsWith('/ui/set')));
  const old = d.socket;
  old.close();
  d.fire(3000);
  assert.notEqual(d.socket, old);
  d.socket.onopen();
  old.receive({ ev: { _model: 'old' } });
  assert.equal(d.reloads(), 0);
  d.socket.receive({ ev: { _model: '9007199254740994' } });
  assert.equal(d.reloads(), 1);
  console.log('Device WS: model change, conflict, pending edges, UTF-8 passed');
})().catch(e => { console.error(e); process.exitCode = 1; });
