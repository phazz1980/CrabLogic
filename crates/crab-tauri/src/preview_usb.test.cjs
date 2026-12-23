const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const read = name => fs.readFileSync(path.join(__dirname, name), 'utf8');
const flush = () => new Promise(resolve => setImmediate(resolve));

test('USB page reads actual widget tags, sends only user commands and locks on disconnect', async () => {
  const panel = { opts: {}, instances: {}, onWrite(fn) { this.write = fn; },
    update(batch) { this.latest = ctx.CL.normalizeValues(batch); },
    setDisconnected() { this.latest = []; } };
  const root = {}, bar = {}, calls = [];
  let poll, session = '1:1', connected = true;
  const ctx = vm.createContext({
    AbortController, URLSearchParams, location: {search: '?source=crab&adapter=usb', hash: '#session'},
    document: { getElementById: name => name === 'panel' ? root : bar, body: {style:{}} },
    setTimeout(fn, ms) { if (ms === 200) poll = fn; }, clearTimeout() {},
    async fetch(url, req) {
      if (url === '/api/get_schema') return {ok:true,json:async()=>({ok:true,result:{logic:{block:[
        {id:'sw',type:'web_switch',row:1},{id:'lamp',type:'web_led',row:2}
      ]}}})};
      assert.equal(req.headers['X-Crab-Preview'],'session');
      calls.push([url,JSON.parse(req.body)]);
      return {ok:connected,json:async()=>({session,port:'COM4',values:{sw:session==='2:1',lamp:true},writable:['sw']})};
    }
  });
  ctx.window = ctx;
  for (const asset of ['core','widgets','adapters']) vm.runInContext(read('../../crab-web/src/dashbord/src/'+asset+'.js'),ctx);
  ctx.CL.Panel = function () { return panel; };
  const view = read('../../crab-web/src/dashbord/view.html').split('<script>').pop().split('var A = CL.adapters[type]')[0];
  vm.runInContext(view + '\n' + read('preview_usb.js') + '\nwindow.startUsbPreview(panel, model, bar);\n}\n})();',ctx);
  await flush();
  assert.equal(root.inert,false);
  assert.match(bar.textContent,/COM4/);
  assert.equal(panel.latest.find(x=>x.tag==='lamp').value,true);
  assert.equal(calls.length,1);
  panel.write({widget:'lamp',tag:'lamp',value:true});
  for (const value of [true,false]) panel.write({widget:'sw',tag:'sw',value});
  await flush();
  assert.deepEqual(calls.slice(1),[true,false].map(value=>['/api/usb/write',{session,widget:'sw',value}]));
  connected = false;
  await poll();
  assert.equal(root.inert,true);
  panel.write({widget:'sw',tag:'sw',value:true});
  await flush();
  assert.equal(calls.length,4);
  connected = true;
  session = '2:1';
  await poll();
  assert.equal(root.inert,false);
  assert.equal(panel.latest.find(x=>x.tag==='sw').value,true);
  assert.equal(calls.length,5);
  panel.write({widget:'sw',tag:'sw',value:false});
  await flush();
  assert.deepEqual(calls.at(-1),['/api/usb/write',{session,widget:'sw',value:false}]);
  session = '3:1';
  await poll();
  assert.equal(calls.length,7);
  panel.write({widget:'sw',tag:'sw',value:true});
  await flush();
  assert.deepEqual(calls.at(-1),['/api/usb/write',{session,widget:'sw',value:true}]);
});
