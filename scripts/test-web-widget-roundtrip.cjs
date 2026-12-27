const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const root = path.resolve(__dirname, '..');
const source = name => fs.readFileSync(path.join(root, name === 'crab-bridge.js' || name === 'editor.js' ? 'crates/crab-web/src/dashboard_overlay' : 'crates/crab-web/src/dashbord/src', name), 'utf8');
const allowed = [...fs.readFileSync(path.join(root, 'ui/src/components/webWidgetHelp.ts'), 'utf8')
  .match(/WEB_WIDGET_BLOCKS = \{([\s\S]+?)\};?/)[1].matchAll(/(\w+): "web_\w+"/g)].map(x => x[1]);
const special = { lamp: 'web_led', number: 'web_value', setpoint: 'web_input', trend: 'web_chart' };
const kind = type => special[type] || ('web_' + type);
const catalog = type => fs.readFileSync(path.join(root, 'library', type, 'block.toml'), 'utf8')
  .split(/\[\[(input|output|param)\]\]/g).slice(1).reduce((result, x, i, items) => {
    if (!(i % 2)) {
      const name = items[i + 1].match(/^name = "([^"]+)"/m)[1];
      result[x][name] = items[i + 1];
    }
    return result;
  }, { input: {}, output: {}, param: {} });
const flush = () => new Promise(setImmediate);
function designer(project, apply, errors) {
  let onChange, renderPanel, listener, pendingTimer, nextModel;
  const messages = [];
  const parent = { postMessage: message => messages.push(message) };
  const context = { URLSearchParams, location: {search:'?embed=1&nostorage=1'},
    parent, addEventListener(type, callback) { if (type === "message") listener = callback; }, console: { error(...args) { errors.push(args); } },
    CrabDash: { onChange(fn) { onChange = fn; }, loadPanel(panel) { renderPanel = panel; }, flushSave() { context.flushSave(); } },
    async crabCall(cmd, args) {
      if (cmd === 'get_schema') return JSON.parse(JSON.stringify(project));
      assert.equal(cmd, 'batch');
      return apply(args.commands);
    }
  };
  context.window = context;
  const env = vm.createContext(context);
  ['core.js', 'widgets.js', 'crab-bridge.js'].forEach(f => vm.runInContext(source(f), env, {filename:f}));
  // Run the designer's own debounce and flush functions with a deterministic clock.
  const editor = source('editor.js').split('  var saveTimer = 0;')[1].split('  function find(')[0];
  Object.assign(context, {
    isView: false, noStorage: true, $: () => ({}),
    setTimeout(fn) { pendingTimer = fn; return 1; },
    clearTimeout() { pendingTimer = null; },
    exportModel: () => nextModel, changeListeners: [panel => onChange(panel)], postToParent() {}
  });
  vm.runInContext('var saveTimer = 0;' + editor, env, {filename:'editor-save.js'});
  return {
    CL:context.CL, panel: () => renderPanel,
    edit(panel) { nextModel = panel; context.save(); },
    leave(id = 1) { listener({ source: parent, data: {type: 'crab-designer', flushSave:id} }); },
    hasTimer: () => Boolean(pendingTimer), messages
  };
}
async function roundtrip(type) {
  let project = {logic:{block:[]}}, errors = [];
  const blockType = kind(type);
  const d = designer(project, commands => {
    const next = JSON.parse(JSON.stringify(project));
    for (const {name, args} of commands) {
      if (name === 'add_block' || name === 'set_params') {
        const block = name === 'add_block' ? {id:args.id, type:args.type} : next.logic.block.find(b => b.id === args.id);
        const params = catalog(block.type).param;
        for (const [key, value] of Object.entries(args.params)) {
          if (!Object.hasOwn(params, key)) throw Error(block.type + ' does not accept ' + key);
          if (params[key].includes('type = "int"') && !Number.isInteger(value)) throw Error('non-int ' + key);
          Object.assign(block, { [key]: value });
        }
        if (name === 'add_block') next.logic.block.push(block);
      } else if (name === 'set_dashboard') next.dashboard = JSON.parse(JSON.stringify(args.dashboard));
      else assert.fail(name);
    }
    Object.assign(project,next);
  }, errors);
  await flush();
  const def = d.CL.widgets[type];
  assert.ok(def, type);
  const panel = d.panel();
  const id = 'test_' + type;
  const props = d.CL.defaultProps(type);
  if (type === "trend") props.integer = true;
  const bind = {};
  if (def.tags?.length) {
    const tag = def.tags[0];
    panel.tags.push({name:id, type:tag.types[0], writable:!!tag.writable, outputOnly:false});
    bind[tag.key] = id;
  }
  panel.widgets.push({type,id,bind, props, x:1,y:1,w:def.size.w,h:def.size.h,placed:true});
  d.edit(panel);
  assert.ok(d.hasTimer(), "edit is still debounced");
  d.leave();
  await flush();
  assert.equal(d.messages[0]?.ok, true, "save is acknowledged before leaving the Web tab");
  assert.ok(!d.hasTimer());
  if (errors.length) throw errors[0][1];
  const logic = project.logic.block.find(b => b.id === id);
  assert.equal(logic?.type, blockType);
  if (type === "trend") assert.equal(logic.integer, true);
  const again = designer(project, () => assert.fail('Unexpected mutation on reopen'), errors);
  await flush();
  assert.equal(again.panel().widgets.find(w => w.id === id)?.type, type);
  assert.equal(again.panel().widgets.find(w => w.id === id)?.placed, true);
}
(async () => {
  let failed = 0;
  for (const type of allowed) {
    try { await roundtrip(type); console.log(type + ' OK'); }
    catch(e) { failed++; console.error(type + ': ' + e); }
  }
  try {
    const requests = [], errors = [];
    const d = designer({logic:{block:[]}}, commands => new Promise((resolve,reject) => {
      requests.push({commands, resolve, reject});
    }), errors);
    await flush();
    const panel = d.panel();
    panel.title = 'First edit';
    d.edit(panel);
    d.leave(1);
    assert.equal(requests.length, 1);
    assert.equal(d.messages.length, 0, 'no acknowledgement while backend is busy');
    panel.title = 'Second edit';
    d.edit(panel);
    d.leave(2);
    assert.equal(requests.length, 1, 'second save does not race the first write');
    requests[0].resolve();
    await flush();
    assert.equal(d.messages.length, 0, 'both switches must wait for the queued edit');
    const second = requests[1].commands.find(c => c.name === 'set_dashboard');
    assert.equal(second.args.dashboard.title, 'Second edit');
    requests[1].reject(Error('save failed'));
    await flush();
    assert.deepEqual(d.messages.map(m => [m.id, m.ok]), [[1,false],[2,false]]);
    d.leave(3);
    assert.equal(requests.length, 3, 'retry the failed save when the user tries to leave again');
    requests[2].resolve();
    await flush();
    assert.equal(d.messages[2]?.ok, true);
    console.log('Immediate switching, queued edits and failed save retry OK');
  } catch(e) { failed++; console.error(e); }
  try {
    for (const [type, blockType] of [['setpoint', 'web_input'], ['select', 'web_select'], ['trend', 'web_chart']]) {
      if (!allowed.includes(type)) continue;
      for (const integer of [true, false]) {
        const errors = [];
        const project = {
          logic: {block: [{ id:'setpoint_mode', type:blockType, integer }]},
          dashboard: { widgets:[{ id:'setpoint_mode', type, placed:true, x:3, y:4, w:6, h:3, props:{integer:!integer, label:'Keep this label'} }] }
        };
        const d = designer(project, () => assert.fail('Opening the web editor must not write to the project'), errors);
        await flush();
        const widget = d.panel().widgets.find(w => w.id === 'setpoint_mode');
        assert.equal(widget.props.integer, integer);
        assert.equal(widget.props.label, 'Keep this label');
        assert.equal(widget.x, 3);
        assert.equal(errors.length, 0);
      }
    }
    console.log('Stale dashboard integer mode reconciles in both directions without changing layout');
  } catch(e) { failed++; console.error(e); }
  if (failed) process.exitCode = 1;
})();
