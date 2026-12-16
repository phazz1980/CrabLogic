const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const source = fs.readFileSync(path.join(__dirname, '../crates/crab-blocks/src/esp32_page.js'), 'utf8');

async function scenario(latency, shouldFail = false, streaming = false) {
  let now = 0, serial = 0, live = 0, peak = 0, write;
  let docs = { hidden: false, getElementById: () => ({}), addEventListener: (_, cb) => { docs.visibility = cb; } };
  const calls = [], updates = [], pending = new Map();
  const schedule = (fn, delay = 0) => { const id = ++serial; pending.set(id, { fn, at: now + delay }); return id; };
  const model = { version: 1, system: false, tags: [{name:'x', type:'bool'}], widgets: [
    { id:'w1', i:0, type:'switch', bind:{value:'x'} },
    { id:'w2', i:1, type:'trend', bind:{value:'y'} }
  ] };
  class Panel {
    onWrite(fn) { write = fn; }
    update(values) { updates.push({ now, values }); }
  }
  function fetch(url, options) {
    const endpoint = url.split('?')[0];
    calls.push({ endpoint, now });
    if (endpoint === '/ui/layout') return Promise.resolve({ ok: true, json: async () => model });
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
  vm.runInNewContext(source, { window: { CL: { Panel, migrate: x => x } }, document: docs,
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
  return { advance, docs, write: () => write({widget:'w1',tag:'x',value:true}),
    get peak() { return peak; }, calls, updates, state: () => calls.filter(x => x.endpoint === '/ui/state').map(x => x.now) };
}

(async () => {
  const fast = await scenario(40);
  await fast.advance(430);
  assert.deepEqual(fast.state(), [0,200,400]);
  fast.write();
  await fast.advance(500);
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
  console.log('Device page: SSE delta, fallback, fast, slow, hidden, write and failure scenarios passed');
})().catch(e => { console.error(e); process.exitCode = 1; });