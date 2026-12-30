const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const source = fs.readFileSync(path.join(__dirname, '../crates/crab-blocks/src/esp32_page.js'), 'utf8');

async function systemCard(search = '', expected = 20) {
  const sockets = [], storage = {};
  const location = {protocol:'http:', host:'board.local', search};
  class WebSocket {
    constructor(url) { this.url = url; sockets.push(this); }
    close() { this.closed = true; }
  }
  let panel, tick, reads = 0;
  const el = (tag, className, textContent) => ({
    className, textContent, children: [], style: {},
    appendChild(child) { this.children.push(child); }
  });
  class Panel {
    constructor() { panel = this; this.page = 0; this.deck = el('div'); }
    setEventStreams(trends, logs) {
      assert.deepEqual(Object.keys(trends), []);
      assert.deepEqual(Object.keys(logs), []);
    }
    onWrite() {}
    _renderSystem() { throw Error('unexpected designer summary'); }
    render() { this.deck.children = []; if (this.page === -1) this._renderSystem(); }
  }
  const info = { ip:'192.0.2.1', sketch:1536*1024, free:512*1024, heap:76*1024, heapAll:278*1024 };
  const fetch = async url => {
    if (url.startsWith('/ui/layout')) return {json:async () => ({version:1, widgets:[{i:0,id:"x",type:"switch"}], tags:[]})};
    if (url.startsWith('/ui/state')) return new Promise(() => {});
    assert.ok(url.startsWith('/ui/info'));
    reads++;
    return {ok:true, json:async () => info};
  };
  const flush = () => new Promise(resolve => setImmediate(resolve));
  vm.runInNewContext(source, {URLSearchParams, location, WebSocket, localStorage:{getItem:k=>storage[k], setItem:(k,v)=>storage[k]=v}, window:{location, CL:{Panel, migrate:x=>x, util:{el}}},
    document:{getElementById:()=>({}), hidden:false, addEventListener(){}}, fetch, performance, AbortController, setTimeout(){}, clearTimeout,
    setInterval(fn) {tick = fn;}});
  await flush();
  tick();
  assert.equal(reads, 0);
  panel.page = -1;
  panel.render();
  await flush();
  const card = panel.deck.children[0];
  assert.equal(card.children.length, 11);
  const interval = card.children[10].children[1];
  assert.equal(interval.value, String(expected));
  interval.value = '5';
  interval.onchange();
  assert.equal(interval.value, String(expected));
  assert.equal(sockets.length, 1);
  assert.equal(sockets[0].url, 'ws://board.local/ui/ws?k=&wsMs=' + expected);
  interval.value = '40';
  interval.onchange();
  assert.equal(storage.crabWsMs, '40');
  assert.ok(sockets[0].closed);
  assert.equal(sockets[1].url, 'ws://board.local/ui/ws?k=&wsMs=40');
  const value = i => card.children[i].children[1].textContent;
  assert.equal(value(1), info.ip);
  assert.equal(value(6), '76 из 278 КБ');
  assert.equal(value(8), '1536 КБ, свободно 512 КБ');
  info.sketch = 0;
  tick();
  await flush();
  assert.equal(value(8), 'Нет данных');
  panel.page = 0;
  panel.render();
  tick();
  assert.equal(reads, 2);
  assert.equal(panel.deck.children.length, 0);
}

async function scenario(latency, shouldFail = false, streaming = false, writeDelay = 0) {
  let now = 0, serial = 0, live = 0, peak = 0, write;
  let docs = { hidden: false, getElementById: () => ({}), addEventListener: (_, cb) => { docs.visibility = cb; } };
  const calls = [], updates = [], pending = new Map(), batches = [];
  const schedule = (fn, delay = 0) => { const id = ++serial; pending.set(id, { fn, at: now + delay }); return id; };
  const model = { version: 1, system: false, tags: [{name:'x', type:'bool'}], widgets: [
    { id:'w1', i:0, type:'switch', bind:{value:'x'} },
    { id:'w2', i:1, type:'trend', bind:{value:'y'} },
    { id:'w3', i:2, type:'logger', bind:{value:'log'} }
  ] };
  class Panel {
    constructor(root, model, options) { assert.equal(options.writeHoldMs, 0); }
    setEventStreams(trends, logs) {
      assert.deepEqual(Object.keys(trends), ['y']);
      assert.deepEqual(Object.keys(logs), ['log']);
    }
    appendTrendSamples(tag, points, gap) { batches.push({tag, points, gap}); }
    appendLogEvents(tag, points) { batches.push({tag, points}); }
    onWrite(fn) { write = fn; }
    update(values) { updates.push({ now, values }); }
  }
  function fetch(url, options) {
    const endpoint = url.split('?')[0];
    calls.push({ endpoint, now, url });
    if (endpoint === '/ui/set' && writeDelay) {
      return new Promise(resolve => schedule(() => resolve({ok:true}), writeDelay));
    }
    if (endpoint === '/ui/layout') return Promise.resolve({ ok: true, json: async () => model });
    if (endpoint === '/ui/stream') {
      const q = new URL(url, 'http://board').searchParams;
      const first = q.get('t') === '0';
      return Promise.resolve({ok: true, headers: {get: () => null}, json: async () => ({
        now: 1000 + now, t: 3, l: 3,
        trend: first ? [[1,950,1],[1,970,3]] : [],
        log: first ? [[2,960,'A'],[2,980,'B']] : []
      })});
    }
    if (endpoint === '/ui/events') {
      if (!streaming) throw Error('SSE should not be opened by a legacy browser');
      const frames = [[10, ': connected\n\n'], [20, 'data: {"0":'], [10, '0}\n\n'], [570, null]];
      return Promise.resolve({ ok: true, headers: { get: () => 'text/event-stream' }, body: {
        getReader: () => ({ read: () => new Promise((resolve, reject) => {
          const [delay, chunk] = frames.shift() || [5, null];
          const id = schedule(() => resolve(chunk === null ?
            { done: true } : { done: false, value: Buffer.from(chunk) }), delay);
          options.signal.addEventListener('abort', () => {
            if (pending.delete(id)) reject(new Error('aborted'));
          }, { once: true });
        }) })
      } });
    }
    if (endpoint !== '/ui/state') return Promise.resolve({ ok: true, json: async () => [] });
    live++; peak = Math.max(peak, live);
    return new Promise((resolve, reject) => {
      const id = schedule(() => { live--; resolve({ ok: !shouldFail, json: async () => [1, 3] }); }, latency);
      options.signal.addEventListener('abort', () => { if (pending.delete(id)) { live--; reject(new Error('aborted')); } }, { once: true });
    });
  }
  function flush() { return new Promise(resolve => setImmediate(resolve)); }
  vm.runInNewContext(source, { URLSearchParams, window: { CL: { Panel, migrate: x => x } }, document: docs,
    localStorage: { getItem: () => '' }, fetch, AbortController, TextDecoder: streaming ? TextDecoder : undefined,
    performance: { now: () => now },
    setTimeout: schedule, clearTimeout: id => pending.delete(id), setInterval() {} });
  async function advance(end) {
    await flush();
    while (true) {
      const next = [...pending].sort((a, b) => a[1].at - b[1].at)[0];
      if (!next || next[1].at > end) break;
      now = next[1].at; pending.delete(next[0]); next[1].fn(); await flush();
    }
    now = end;
  }
  return { advance, docs, write: (value = true) => write({widget:'w1',tag:'x',value}),
    get peak() { return peak; }, calls, updates, batches, state: () => calls.filter(x => x.endpoint === '/ui/state').map(x => x.now) };
}

(async () => {
  await systemCard();
  await systemCard('?wsMs=35', 35);
  const fast = await scenario(40);
  await fast.advance(430);
  const streams = fast.calls.filter(c => c.endpoint === '/ui/stream');
  assert.match(streams[0].url, /tm=2&lm=4&t=0&l=0/);
  assert.match(streams[1].url, /tm=2&lm=4&t=3&l=3/);
  assert.deepEqual(fast.batches.map(b => [b.tag, ...b.points.map(p => p[1])]), [['y',1,3],['log','A','B']]);
  assert.equal(fast.batches[0].points[1][0] - fast.batches[0].points[0][0], 20);
  assert.deepEqual(fast.state(), [0,200,400]);
  fast.write();
  await fast.advance(500);
  assert.equal(fast.updates.find(row => row.now === 440).values.x, undefined, 'ignore pre-write snapshot');
  assert.equal(fast.updates.find(row => row.now === 440).values.y, 3, 'unrelated data still updates');
  assert.equal(fast.updates.find(row => row.now === 480).values.x, true, 'fresh state is immediate');
  assert.deepEqual(fast.state(), [0,200,400,440]);
  assert.equal(fast.peak, 1);
  await fast.advance(650);
  assert.equal(fast.calls.some(x => x.endpoint === '/ui/hist'), false);
  await fast.advance(730);
  assert.equal(fast.calls.find(x => x.endpoint === '/ui/hist').now, 700);
  fast.docs.hidden = true; fast.docs.visibility();
  const n = fast.state().length;
  await fast.advance(1330);
  assert.equal(fast.state().length, n);
  fast.docs.hidden = false; fast.docs.visibility();
  await fast.advance(1340);
  assert.equal(fast.state().at(-1), 1330);
  const slow = await scenario(380);
  await slow.advance(1120);
  assert.deepEqual(slow.state(), [0,455,910]);
  assert.equal(slow.peak, 1);
  const offline = await scenario(40, true);
  await offline.advance(1050);
  assert.deepEqual(offline.state(), [0,1040]);
  const stalled = await scenario(8000);
  await stalled.advance(4010);
  assert.deepEqual(stalled.state(), [0,4000]);
  assert.equal(stalled.peak, 1);
  const events = await scenario(40, false, true);
  await events.advance(500);
  assert.deepEqual(events.state(), [0], 'normal polling stops after SSE connects');
  assert.equal(events.updates.some(row => row.now === 40 && row.values.x === false), true, 'split SSE messages update the widget');
  assert.equal(events.peak, 1);
  await events.advance(850);
  assert.deepEqual(events.state(), [0,610,810], 'polling resumes as soon as the stream ends');
  const ack = await scenario(60, false, true, 100);
  await ack.advance(15);
  ack.write(false);
  await ack.advance(45);
  assert.equal(ack.updates.at(-1).values.x, false, 'SSE confirms even before HTTP completes');
  await ack.advance(150);
  assert.deepEqual(ack.state(), [0], 'confirmed write needs no repair poll');
  const rapid = await scenario(60, false, true, 100);
  await rapid.advance(15);
  rapid.write(true);
  rapid.write(false);
  await rapid.advance(300);
  assert.deepEqual(rapid.calls.filter(c => c.endpoint === '/ui/set').map(c => [c.now, new URL(c.url,'http://board').searchParams.get('v')]),
    [[15, '1'], [115, '0']], 'button edges are sent in order');
  assert.deepEqual(rapid.state(), [0,215], 'missing SSE confirmation triggers an immediate read');
  console.log('Device page: SSE delta, fallback, fast, slow, hidden, write and failure scenarios passed');
})().catch(e => { console.error(e); process.exitCode = 1; });
