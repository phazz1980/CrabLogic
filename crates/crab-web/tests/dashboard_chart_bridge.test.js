// Run: node --test crates/crab-web/tests/dashboard_chart_bridge.test.js
'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const source = fs.readFileSync(path.join(__dirname, '../src/dashboard_overlay/crab-bridge.js'), 'utf8');
const clone = x => JSON.parse(JSON.stringify(x));
const later = () => new Promise(resolve => setImmediate(resolve));
async function bridge(schema) {
  let panel, changed, events = [];
  const model = clone(schema);
  const CL = { FORMAT_VERSION: 1, widgets: {trend: {size:{w:12,h:8},tags:[{key:'value',types:['number','bool']},{key:'value2',types:['number','bool'],optional:true}]}},
    resolveType(t) { return t === 'web_chart' ? 'trend' : t; }, defaultProps() { return {integer:false,label:'',min:0,max:0}; }, migrate:clone };
  const dash={ loadPanel(p) {panel=clone(p);}, onChange(fn) {changed=fn;}, getPanel(){return panel;}, flushSave(){}, hasPendingSave(){return false;} };
  const window={CL,CrabDash:dash,addEventListener(){},parent:{},crabCall(name,args){
    if(name==='get_schema')return Promise.resolve(clone(model));
    assert.equal(name,'batch'); events.push(clone(args.commands));
    for (const {name:op,args:a} of args.commands) {
      let b=model.logic.block.find(b=>b.id===a.id);
      if(op==='set_params')Object.assign(b,a.params);
      else if(op==='add_block')model.logic.block.push({id:a.id,type:a.type,...a.params});
      else if(op==='rename_block') {b.id=a.new_id; for (const c of model.logic.block) if(c.series_owner===a.id)c.series_owner=a.new_id;}
      else if(op==='remove_block'||op==='remove_tag')model.logic.block=model.logic.block.filter(b=>b.id!==a.id && (op!=='remove_tag'||b.series_owner!==a.id));
      else if(op==='set_dashboard')model.dashboard=clone(a.dashboard);
    }
    return Promise.resolve({ok:true});
  }};
  vm.runInNewContext(source,{window, location:{search:''},URLSearchParams,console:{error(){}},setInterval(){}});
  await later(); return { model, events, panel:()=>clone(panel), save:async p=>{changed(p);await later();}, get:()=>model.logic.block };
}
function block(id, signal=0, owner='', series=0) {return {type:'web_chart',id,signal,series_owner:owner,series_index:series,row: owner?0:1,integer:signal===2};}
const base=()=>({logic:{block:[{id:'ui',type:'web_ui'},block('trend')]}});
test('adds independently typed secondary slots, preserves widget id, renames and removes children', async()=>{
  const b=await bridge(base()); let p=b.panel();
  p.widgets[0].bind={value:'trend',value2:'second',value3:'third',value4:'fourth'};
  p.tags.push({name:'second',type:'number',cType:'int'}, {name:'third',type:'bool'}, {name:'fourth',type:'number',cType:'float'});
  await b.save(p);
  assert.deepEqual(b.get().filter(x=>x.type==='web_chart').map(x=>[x.id,x.signal,x.series_owner]),[['trend',1,''],['second',2,'trend'],['third',3,'trend'],['fourth',1,'trend']]);
  const after=await bridge(b.model); p=after.panel(); assert.equal(p.widgets.length,1);
  assert.deepEqual(p.widgets[0].bind,{value:'trend',value2:'second',value3:'third',value4:'fourth'});
  assert.equal(p.tags.find(t=>t.name==='third').type,'bool');
  const t=p.tags.find(t=>t.name==='third'); t.name='renamed'; p.widgets[0].bind.value3='renamed';
  delete p.widgets[0].bind.value2; p.tags=p.tags.filter(t=>t.name!=='second');
  await after.save(p);
  const ops=after.events.at(-1); assert.ok(ops.some(x=>x.name==='rename_block'&&x.args.id==='third'&&x.args.new_id==='renamed'));
  assert.ok(ops.some(x=>x.name==='remove_tag'&&x.args.id==='second'));
  assert.equal(after.get().find(x=>x.id==='renamed').series_index,3);
  assert.ok(!after.get().some(x=>x.id==='second'));
  const dup=await bridge(after.model); p=dup.panel(); p.widgets[0].bind.value5='fourth';
  await dup.save(p); assert.equal(dup.events.length,0);
  const deleted=await bridge(after.model); p=deleted.panel(); p.widgets=[]; p.tags=[];
  await deleted.save(p); assert.equal(deleted.get().filter(x=>x.type==='web_chart').length,0);
});
test('legacy saved value2 without a schema block survives reopening and materializes on save',async()=>{
 const s=base(); s.dashboard={version:1,widgets:[{id:'trend',type:'trend',bind:{value:'trend',value2:'old_second'},props:{integer:false}}],tags:[{name:'trend',type:'number',cType:'float'},{name:'old_second',type:'bool'}]};
 const b=await bridge(s); const p=b.panel(); assert.equal(p.widgets[0].bind.value2,'old_second');
 assert.equal(b.get().find(x=>x.id==='old_second').signal,3); // Materialized automatically on open.
 await b.save(p); assert.equal(b.get().filter(x=>x.id==='old_second').length,1);
});

test('device adapter requests all trend slot samples, including bit 31 and bool state, and independent history',async()=>{
 const raw={version:1,system:false,tags:[{name:'a',type:'number',i:0,s:2},{name:'b',type:'bool',i:1,s:5},{name:'c',type:'number',i:31,s:7}],widgets:[{id:'a',type:'trend',i:0,page:0,bind:{value:'a',value2:'b',value3:'c'}}]};
 let timers=[],requests=[],samples={},state={},streams,panel; const timerIds=new Set();
 const CL={migrate(x){const m=clone(x);m.tags.forEach(t=>delete t.i);return m;},Panel:function(){panel=this;this.history={};this.page=0;this.onWrite=()=>{};this.render=()=>{};this.update=x=>Object.assign(state,x);this.setEventStreams=x=>{streams=clone(x);};this.appendTrendSamples=(tag,pts)=>{samples[tag]=clone(pts);};}};
 const headers={get(){return null;}};
 const fetch=async uri=>{requests.push(uri);let data;
  if(uri.startsWith('/ui/layout'))data=raw;
  else if(uri.startsWith('/ui/state'))data={0:1.5,1:1,31:7.25};
  else if(uri.startsWith('/ui/stream'))data={trend:[[0,100,1.5],[1,101,1],[31,102,7.25]],log:[],t:1,l:0,now:102};
  else if(uri.startsWith('/ui/hist'))data=[0,1];
  else throw Error(uri);
  return {ok:true,status:200,headers,json:async()=>clone(data)};
 };
 const window={CL,location:{search:''}}; const document={getElementById:()=>({}),body:{style:{}},addEventListener(){},hidden:false};
 const setTimeout=(fn,delay)=>{const entry={fn,delay};timers.push(entry);timerIds.add(entry);return entry;};
 const clearTimeout=entry=>timerIds.delete(entry);
 const source2=fs.readFileSync(path.join(__dirname,'../../crab-blocks/src/esp32_page.js'),'utf8');
 vm.runInNewContext(source2,{window,document,fetch,AbortController,URLSearchParams,localStorage:{getItem(){return null;}},setTimeout,clearTimeout,performance:{now:()=>1},Date,console,encodeURIComponent});
 await later(); assert.deepEqual(state,{a:1.5,b:true,c:7.25}); assert.deepEqual(streams,{a:true,b:true,c:true});
 for (const t of timers.slice()) if(timerIds.has(t)&&(t.delay===0||(t.delay>=600&&t.delay<=800))) {timerIds.delete(t);t.fn();}
 await later(); const request=requests.find(u=>u.startsWith('/ui/stream'));assert.match(request,/tm=2147483651/);
 assert.equal(samples.a[0][1],1.5); assert.equal(samples.b[0][1],1); assert.equal(samples.c[0][1],7.25);
 for (const idx of [0,1,31]) assert.ok(requests.some(r=>r.startsWith('/ui/hist?i='+idx+'&')));
 for (const [tag,period] of [['a',2],['b',5],['c',7]]) assert.equal(panel.history[tag][1][0]-panel.history[tag][0][0],period*1000);
});

test('USB debug preview maps every graph tag instead of only its widget id', async()=>{
 let received,requests=[];
 const source3=fs.readFileSync(path.join(__dirname,'../../crab-tauri/src/preview_usb.js'),'utf8');
 const window={},location={hash:'#token'},document={getElementById:()=>({})};
 const fetch=async (uri)=>{requests.push(uri);return {ok:true,json:async()=>({session:'1',values:{a:1.25,b:true,c:42},writable:[],port:'COM19'})}};
 vm.runInNewContext(source3,{window,location,document,fetch,AbortController,setTimeout:()=>0,clearTimeout(){},CL:{}});
 const panel={opts:{},instances:{},onWrite(){},update(p){received=clone(p);}};
 window.startUsbPreview(panel,{widgets:[{id:'a',type:'trend',bind:{value:'a',value2:'b',value3:'c'}}]},{});
 await later(); assert.deepEqual(received,{values:{a:1.25,b:true,c:42}});assert.deepEqual(requests,['/api/usb/values']);
});

test('successive graph series renames retain the original schema identity on cloned snapshots',async()=>{
 const s=base(); s.logic.block.push(block('b',2,'trend',2));
 const b=await bridge(s);const live=b.panel();
 live.tags.find(t=>t.name==='b').name='c';live.widgets[0].bind.value2='c';
 await b.save(clone(live));
 // The live editor still remembers _crabId=b, not the acknowledged rename c.
 live.tags.find(t=>t.name==='c').name='d';live.widgets[0].bind.value2='d';
 await b.save(clone(live));
 assert.ok(b.events.at(-1).some(x=>x.name==='rename_block'&&x.args.id==='c'&&x.args.new_id==='d'));
 assert.equal(b.get().filter(x=>x.type==='web_chart').length,2);
});

test('new pending primary and secondary tags rename before a schema refresh without recreating blocks',async()=>{
 const b=await bridge({logic:{block:[{id:'ui',type:'web_ui'}]}});
 const live=b.panel(); live.widgets.push({id:'new_plot',type:'trend',bind:{value:'new_plot',value2:'new_line'},props:{integer:false}});
 live.tags.push({name:'new_plot',_crabId:'new_plot',type:'number',cType:'float'},{name:'new_line',_crabId:'new_line',type:'bool'});
 await b.save(clone(live));
 assert.ok(b.get().some(x=>x.id==='new_plot'));assert.ok(b.get().some(x=>x.id==='new_line'));
 live.widgets[0].id='changed_plot';live.widgets[0].bind={value:'changed_plot',value2:'changed_line'};
 live.tags[0].name='changed_plot';live.tags[1].name='changed_line';
 await b.save(clone(live));
 const ops=b.events.at(-1);
 assert.ok(ops.some(x=>x.name==='rename_block'&&x.args.id==='new_plot'&&x.args.new_id==='changed_plot'));
 assert.ok(ops.some(x=>x.name==='rename_block'&&x.args.id==='new_line'&&x.args.new_id==='changed_line'));
 assert.ok(!ops.some(x=>x.name==='remove_tag'||x.name==='add_block'));
 assert.equal(b.get().find(x=>x.id==='changed_line').series_owner,'changed_plot');
});

function promote(panel, newName) {
 const w=panel.widgets[0], old=w.bind.value;
 const key=Object.keys(w.bind).filter(k=>k!=='value').sort((a,b)=>Number(a.slice(5))-Number(b.slice(5)))[0];
 const tag=panel.tags.find(t=>t.name===w.bind[key]);
 if(newName)tag.name=newName;
 w.id=tag.name; w._crabId=tag._crabId||tag.name; w.bind.value=tag.name; delete w.bind[key];
 panel.tags=panel.tags.filter(t=>t.name!==old);
 return w;
}
test('removing the primary promotes its real secondary and reparents children before cascade',async()=>{
 const s=base(); s.logic.block.push(block('b',2,'trend',2),block('c',3,'trend',3));
 const b=await bridge(s); let p=b.panel(); const w=promote(p);
 assert.equal(w.id,'b'); assert.equal(w._crabId,'b');
 await b.save(p);
 const ops=b.events.at(-1), remove=ops.findIndex(x=>x.name==='remove_tag'&&x.args.id==='trend');
 assert.ok(remove>=0);
 const promotion=ops.findIndex(x=>x.name==='set_params'&&x.args.id==='b'&&x.args.params.series_owner===''&&x.args.params.series_index===0&&x.args.params.row===1);
 const reparent=ops.findIndex(x=>x.name==='set_params'&&x.args.id==='c'&&x.args.params.series_owner==='b');
 assert.ok(promotion>=0&&promotion<remove); assert.ok(reparent>=0&&reparent<remove);
 assert.ok(!ops.some(x=>x.name==='rename_block'||x.name==='add_block'));
 assert.equal(b.get().find(x=>x.id==='b').signal,2); assert.equal(b.get().find(x=>x.id==='c').signal,3);
 const reopened=await bridge(b.model); p=reopened.panel(); assert.equal(p.widgets.length,1);
 assert.deepEqual(p.widgets[0].bind,{value:'b',value3:'c'});
 promote(p); await reopened.save(p);
 assert.deepEqual(reopened.get().filter(x=>x.type==='web_chart').map(x=>[x.id,x.series_owner,x.signal]),[['c','',3]]);
 const final=await bridge(reopened.model); assert.deepEqual(final.panel().widgets[0].bind,{value:'c'});
});
test('promoted child already renamed by cloned editor retains its actual schema owner',async()=>{
 const s=base(); s.logic.block.push(block('b',2,'trend',2),block('c',3,'trend',3));
 const b=await bridge(s); const live=b.panel();
 live.tags.find(t=>t.name==='b').name='renamed_b'; live.widgets[0].bind.value2='renamed_b';
 await b.save(clone(live));
 promote(live,'promoted_b'); await b.save(clone(live));
 const ops=b.events.at(-1);
 assert.ok(ops.some(x=>x.name==='rename_block'&&x.args.id==='renamed_b'&&x.args.new_id==='promoted_b'));
 assert.ok(!ops.some(x=>x.name==='rename_block'&&x.args.id==='trend'));
 assert.equal(b.get().find(x=>x.id==='c').series_owner,'promoted_b');
 assert.equal(b.get().find(x=>x.id==='promoted_b').series_owner,'');
});
test('new pending child promoted before save adds new owner and keeps existing remaining child',async()=>{
 const s=base(); s.logic.block.push(block('c',3,'trend',3));
 const b=await bridge(s); const p=b.panel();
 p.widgets[0].bind.value2='new_child'; p.tags.push({name:'new_child',_crabId:'new_child',type:'number',cType:'int'});
 promote(p,'new_primary'); await b.save(p);
 const ops=b.events.at(-1);
 assert.ok(ops.some(x=>x.name==='add_block'&&x.args.id==='new_primary'));
 assert.ok(!ops.some(x=>x.name==='rename_block'));
 assert.equal(b.get().find(x=>x.id==='c').series_owner,'new_primary');
 assert.equal(b.get().find(x=>x.id==='new_primary').signal,2);
});