// Run only with an isolated packaged editor and synthetic project.
// Discover only on the dedicated loopback fixture; no upload, debug or USB API.
import assert from "node:assert/strict";
const port = Number(process.env.CRAB_MQTT_EDITOR_TEST_PORT);
assert(Number.isInteger(port) && port > 1024 && port < 65536);
const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const matches = pages.filter(p => p.type === "page" && p.url === "http://tauri.localhost/");
assert.equal(matches.length, 1, "exactly one isolated test editor");
const ws = new WebSocket(matches[0].webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
let serial=0; const pending=new Map();
ws.onmessage=({data})=>{const m=JSON.parse(data), p=pending.get(m.id);if(p){pending.delete(m.id);m.error?p.reject(Error(JSON.stringify(m.error))):p.resolve(m.result)}};
function call(method, params={}) {return new Promise((resolve,reject)=>{const id=++serial;pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}))});}
async function ev(expression) {const r=await call("Runtime.evaluate",{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.text+": "+r.exceptionDetails.exception?.description);return r.result.value;}
async function until(expression) {for(let i=0;i<60;i++){let v=await ev(expression);if(v)return v;await new Promise(r=>setTimeout(r,100));}throw Error(`timeout: ${expression}`)}
const clickText = text => ev(`(()=>{const b=[...document.querySelectorAll('button')].find(x=>x.offsetParent!==null&&x.innerText.trim()===${JSON.stringify(text)});if(!b)throw Error('button not found');b.click();return true})()`);
const settings = () => ev(`window.__TAURI_INTERNALS__.invoke('project_settings').then(s=>({mqtt_ota_enabled:s.mqtt_ota_enabled,mqtt_service_enabled:s.mqtt_service_enabled}))`);
try {
  const initial=await settings();assert.equal(initial.mqtt_ota_enabled,false);assert.equal(initial.mqtt_service_enabled,true);
  console.log("project starts disabled, controller MQTT service enabled", initial);
  await ev(`document.querySelector('button[aria-label="Меню"]').click()`);
  await clickText("Проект");
  await clickText("Настройки МК…");
  await until(`!![...document.querySelectorAll('button')].find(x=>x.innerText.trim()==='Проект'&&x.offsetParent!==null)`);
  await clickText("Проект");
  const check=`document.querySelector('button[role="switch"][aria-label="Обновление ядра через MQTT"]')`;
  await until(`!!${check}`);
  assert.equal(await ev(`${check}.getAttribute('aria-checked')`),"false");
  await ev(`${check}.click()`);assert.equal(await ev(`${check}.getAttribute('aria-checked')`),"true");
  await clickText("Сохранить");await until(`!${check}`);
  assert.equal((await settings()).mqtt_ota_enabled,true);
  console.log("settings toggle saved true through real editor backend");
  // The actual backend now searches only the isolated loopback broker with synthetic signing pins.
  await ev(`(()=>{const s=document.querySelector('select[aria-label="Порт"]');if(!s)throw Error('port picker missing');s.value='__net';s.dispatchEvent(new Event('change',{bubbles:true}));return true})()`);
  await until(`!![...document.querySelectorAll('button')].find(x=>x.innerText.trim()==='Поиск MQTT'&&x.offsetParent!==null)`);
  await clickText("Поиск MQTT");
  await until(`!![...document.querySelectorAll('button')].find(x=>x.innerText.includes('test-verified'))`);
  const rows=await ev(`JSON.stringify([...document.querySelectorAll('button')].filter(x=>x.innerText.includes('test-')).map(x=>({text:x.innerText,disabled:x.disabled})))`);
  const results=JSON.parse(rows);assert.equal(results.length,3);assert.equal(results.find(x=>x.text.includes('test-verified')).disabled,false);assert.equal(results.find(x=>x.text.includes('test-unverified')).disabled,true);assert.equal(results.find(x=>x.text.includes('test-old')).disabled,true);
  await ev(`[...document.querySelectorAll('button')].find(x=>x.innerText.includes('test-verified')).click()`);
  assert.equal(await ev(`document.querySelector('input[aria-label="Адрес платы"]').value`),"mqtt:c6-012345abcdef");
  await clickText("Применить");
  await until(`document.querySelector('select[aria-label="Порт"] option[value="__net"]').textContent.includes('mqtt:c6-012345abcdef')`);

  console.log("verified MQTT target selected; old and unverified targets disabled; real signed discovery on isolated broker; no hardware accessed");
  // Reset the isolated project to default after the test without touching any board.
  await ev(`window.__TAURI_INTERNALS__.invoke('project_settings').then(s=>window.__TAURI_INTERNALS__.invoke('save_project_settings',{settings:{...s,mqtt_ota_enabled:false}})).then(()=>true)`);
  assert.equal((await settings()).mqtt_ota_enabled,false);
}finally {ws.close()}
