const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const web = path.join(__dirname, '..', 'crates', 'crab-web', 'src');
const run = (env, file) => vm.runInContext(fs.readFileSync(path.join(web, file), 'utf8'), env, { filename: file });
const turn = () => new Promise(setImmediate);

async function bridgeDoesNotRevealOldReads() {
  let receive, current, editing = false;
  const requests = [], renders = [], messages = [];
  const parent = { postMessage: m => messages.push(m) };
  const env = vm.createContext({
    URLSearchParams, location: { search: '?embed=1&nostorage=1&frameDocument=B' }, parent,
    console,
    addEventListener(type, cb) { if (type === 'message') receive = cb; },
    CrabDash: {
      onChange() {}, flushSave() {}, hasPendingSave: () => editing,
      loadPanel(panel) { current = panel; renders.push(panel.title); return true; },
      getSchema: () => ({}), getPanel: () => current,
    },
    crabCall(cmd) {
      assert.equal(cmd, 'get_schema');
      return new Promise(resolve => requests.push(resolve));
    },
  });
  env.window = env;
  for (const name of ['core.js', 'widgets.js', 'crab-bridge.js']) run(env, (name === 'crab-bridge.js' ? 'dashboard_overlay/' : 'dashbord/src/') + name);
  const refresh = () => receive({ source: parent, data: { type: 'crab-designer', reload: true } });
  const project = title => ({ logic: { block: [] }, dashboard: { title, pages: ['Главная'], widgets: [], tags: [] } });
  assert.equal(requests.length, 1);
  assert.equal(messages.length, 0, 'iframe load alone does not reveal demo/old data');
  refresh();
  assert.equal(requests.length, 2);
  requests[1](project('Project B'));
  await turn();
  assert.deepEqual(renders, ['Project B']);
  assert.equal(messages.length, 1);
  assert.equal(messages[0].type, 'crab-view-ready');
  assert.equal(messages[0].frameDocument, 'B');
  assert.equal(messages[0].panel.title, 'Project B');
  requests[0](project('Project A'));
  await turn();
  assert.deepEqual(renders, ['Project B'], 'a late old read must not render');
  editing = true;
  refresh();
  assert.equal(requests.length, 2, 'a reload must not overwrite a deferred widget edit');
  editing = false;
  refresh();
  assert.equal(requests.length, 3);
  editing = true;
  requests[2](project('Project B before edit'));
  await turn();
  assert.deepEqual(renders, ['Project B'], 'an edit that begins during a read must not be overwritten');
}

async function displayOnlyRendersTheLatestResponse() {
  const requests = [], renders = [], intervals = new Map();
  const env = vm.createContext({
    URLSearchParams, location: { search: '' },
    document: {
      addEventListener() {}, getElementById: () => null, createElement: () => ({}),
      querySelector: () => null, hidden: false,
    },
    addEventListener() {},
    fetch: () => Promise.resolve({}), setInterval: (f, ms) => intervals.set(ms, f),
    render() { renders.push(vm.runInContext('schema.name', env)); },
    crabCall(cmd) {
      assert.equal(cmd, 'get_schema');
      return new Promise(resolve => requests.push(resolve));
    },
  });
  env.window = env;
  run(env, 'common.js');
  const first = env.reload();
  const second = env.reload();
  requests[1]({ name: 'Display B' });
  assert.equal(await second, true);
  requests[0]({ name: 'Display A' });
  assert.equal(await first, false);
  assert.deepEqual(renders, ['Display B']);
  env.startPolling();
  const poll = intervals.get(2000);
  const old = poll();
  await poll();
  assert.equal(requests.length, 3, 'slow polls do not overlap or starve each other');
  const latest = env.reload();
  requests[3]({ name: 'Display B refreshed' });
  await latest;
  requests[2]({ name: 'Display A stale poll' });
  await old;
  assert.deepEqual(renders, ['Display B', 'Display B refreshed']);
  const pending = env.reload();
  await poll();
  assert.equal(requests.length, 5, 'a periodic request must not overtake an explicit reload');
  requests[4]({ name: 'Display C' });
  await pending;
  assert.deepEqual(renders, ['Display B', 'Display B refreshed', 'Display C']);
}

(async () => {
  await bridgeDoesNotRevealOldReads();
  await displayOnlyRendersTheLatestResponse();
  console.log('Web document readiness, pending edits, explicit reload and display polling races OK');
})().catch(error => { console.error(error); process.exitCode = 1; });
