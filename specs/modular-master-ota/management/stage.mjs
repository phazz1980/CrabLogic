import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const layout = process.argv[2];
if (!['ota8','ota16'].includes(layout)) throw Error('Укажите ota8 или ota16');
const stage = path.join(root,'.m',`mgmt-${layout}`);
const master = path.join(stage,'firmware','master-rs');
const src = path.join(root,'firmware','master-rs');
const own = path.join(root,'specs','modular-master-ota','management');
const marker = path.join(stage,'.crab-management');
if (!fs.existsSync(stage)) {
  fs.mkdirSync(path.dirname(master),{recursive:true});
  fs.cpSync(src,master,{recursive:true,filter:p=>!['.deps','target'].includes(path.basename(p))});
  fs.writeFileSync(marker,'isolated management build');
  for (const [d,s] of [[path.join(master,'.deps'),path.join(src,'.deps')],
      ...['crates','experiments','.embuild'].map(n=>[path.join(stage,n),path.join(root,n)])]) fs.symlinkSync(s,d,'junction');
}
if (!fs.existsSync(marker) || fs.realpathSync(master).toLowerCase() !== master.toLowerCase()) throw Error('Недопустимый staging');
// Refresh the staged source tree on every build. Earlier stages may predate
// changes in the master; generated overrides below are reapplied afterwards.
function syncSource(from, to) {
  const parent=fs.realpathSync(path.dirname(to));
  if (parent.toLowerCase()!==master.toLowerCase() && !parent.toLowerCase().startsWith(master.toLowerCase()+path.sep)) throw Error('Недопустимый каталог staging');
  if (fs.existsSync(to) && (fs.lstatSync(to).isSymbolicLink() || fs.realpathSync(to).toLowerCase()!==to.toLowerCase())) throw Error('Ссылка в staging');
  fs.mkdirSync(to,{recursive:true});
  const names=new Set(fs.readdirSync(from));
  for (const entry of fs.readdirSync(to,{withFileTypes:true})) {
    if (names.has(entry.name) || to.toLowerCase()===path.join(master,'src','board').toLowerCase() && entry.name==='management') continue;
    // Stale staged files can affect compilation. Refuse unexpected directories
    // or links; remove only ordinary files in the verified staging directory.
    if (!entry.isFile() || entry.isSymbolicLink()) throw Error('Устаревший каталог или ссылка staging: '+entry.name);
    fs.unlinkSync(path.join(to,entry.name));
  }
  for (const entry of fs.readdirSync(from,{withFileTypes:true})) {
    const a=path.join(from,entry.name), b=path.join(to,entry.name);
    if (entry.isSymbolicLink() || fs.existsSync(b) && (fs.lstatSync(b).isSymbolicLink() || fs.realpathSync(b).toLowerCase()!==b.toLowerCase())) throw Error('Ссылка в исходниках или staging');
    if (entry.isDirectory()) syncSource(a,b);
    else if (entry.isFile()) {
      const bytes=fs.readFileSync(a);
      if (!fs.existsSync(b) || !bytes.equals(fs.readFileSync(b))) fs.writeFileSync(b,bytes);
    }
  }
}
syncSource(path.join(src,'src'),path.join(master,'src'));
syncSource(path.join(src,'components'),path.join(master,'components'));
const read = p=>fs.readFileSync(p,'utf8').replace(/\r\n/g,'\n');
const write = (p,t)=>{
  const parent = fs.realpathSync(path.dirname(p));
  if (!parent.toLowerCase().startsWith(master.toLowerCase()+path.sep) && parent.toLowerCase()!==master.toLowerCase()) throw Error('Запись вне staging');
  if (fs.existsSync(p) && fs.realpathSync(p).toLowerCase()!==p.toLowerCase()) throw Error('Недопустимая ссылка');
  if (!fs.existsSync(p) || read(p)!==t) fs.writeFileSync(p,t);
};
write(path.join(master,'build.rs'),read(path.join(src,'build.rs')));
const replace = (s,a,b)=>{ if(s.split(a).length!==2) throw Error('Неоднозначная замена: '+a); return s.replace(a,b); };
let cargo = read(path.join(src,'Cargo.toml'));
cargo = replace(cargo,'transient4-control = ["transient4-storage", "dep:crab-update", "dep:sha2", "dep:crc32fast"]','transient4-control = ["transient4-storage"]');
cargo = replace(cargo,'crab-update = { path = "../../crates/crab-update", optional = true }','crab-update = { path = "../../crates/crab-update", default-features = false }');
cargo = replace(cargo,'sha2 = { version = "0.10", optional = true }','sha2 = "0.10"');
cargo = replace(cargo,'crc32fast = { version = "1", optional = true }','crc32fast = "1"');
cargo = replace(cargo,'[dependencies]\n','[dependencies]\nserde = { version = "1", features = ["derive"] }\nserde_json = "1"\np256 = { version = "0.13", default-features = false, features = ["ecdsa"] }\n');
write(path.join(master,'Cargo.toml'),cargo);
const lock = path.join(master,'Cargo.lock');
write(lock,read(path.join(own,'master-Cargo.lock')));
const board = path.join(master,'src','board');
const mg = path.join(board,'management'); fs.mkdirSync(mg,{recursive:true});
for (const f of ['mod.rs','config.rs','core_flash.rs','journal.rs','direct.rs','mqtt.rs','provision.rs','rng.rs','net_validate.rs']) write(path.join(mg,f),read(path.join(own,f)));
write(path.join(mg,'layout.rs'),`use super::Layout;\npub const LAYOUT: Layout = Layout::${layout==='ota8'?'Ota8':'Ota16'};\npub const NAME: &str = "${layout}-v1";\npub const CAPACITY: u32 = ${layout==='ota8'?0x800000:0x1000000};\npub const SLOT_SIZE: u32 = ${layout==='ota8'?0x280000:0x300000};\n`);
let mod = read(path.join(src,'src/board/mod.rs'));
mod = replace(mod,'mod analog;','mod management;\nmod analog;');
mod = replace(mod,'pub fn main() {','pub fn main() {\n    sys::link_patches();\n    if management::start() { management::maintenance_usb(); return; }');
mod = replace(mod,'        let safe = boot_guard::safe(master.bad_boots);','        let safe = boot_guard::safe(master.bad_boots) || management::pending_boot();');
mod = replace(mod,'                    if !io::start() {\n                        println!("err io thread");\n                    }','                    let usb_ready = io::start();\n                    if !usb_ready { println!("err io thread"); }\n                    let mut check = Cycle::new(10);\n                    let dt = check.begin(tick::now_us());\n                    if management::pending_boot() { master.scan(dt); }\n                    let overrun = check.end(tick::now_us());\n                    management::healthy(usb_ready && !overrun && check.steps == 1);\n                    if management::pending_boot() {\n                        println!("err candidate health, application stopped; USB recovery");\n                        loop { std::thread::sleep(std::time::Duration::from_millis(500)); }\n                    }');
mod = replace(mod,'                Err(e) => println!("err {e}"),','                Err(e) => { management::healthy(false); println!("err {e}"); },');
write(path.join(board,'mod.rs'),mod);
let net = read(path.join(src,'src/board/net.rs'));
net = replace(net,'fn set_number(code: i32, value: i32) -> i32 {','fn set_number(code: i32, value: i32) -> i32 {\n    if super::management::config().is_some_and(|c| c.wifi_enabled) && code == 1 { return 0; }');
net = replace(net,'fn set_text(code: i32, ptr: i32, len: i32, mem: &Mem<\'_>) -> i32 {','fn set_text(code: i32, ptr: i32, len: i32, mem: &Mem<\'_>) -> i32 {\n    if super::management::config().is_some_and(|c| c.wifi_enabled) && (1..=7).contains(&code) { return 0; }');
net = replace(net,'fn set_mode(mode: i32) -> i32 {','fn set_mode(mode: i32) -> i32 {\n    if super::management::config().is_some_and(|c| c.wifi_enabled) { return 0; }');
net = replace(net,'fn radio_idle(now: u32) -> bool {','fn radio_idle(now: u32) -> bool {\n    if super::management::config().is_some_and(|c| c.wifi_enabled) { return false; }');
write(path.join(board,'net.rs'),net+'\n'+read(path.join(own,'net_hook.rs')));
let eth = read(path.join(src,'src/board/eth.rs'));
eth = replace(eth,'fn set_number(code: i32, value: i32) -> i32 {','fn set_number(code: i32, value: i32) -> i32 {\n    if super::management::config().is_some_and(|c| c.eth_enabled) { return 0; }');
eth = replace(eth,'fn set_text(code: i32, ptr: i32, len: i32, mem: &Mem<\'_>) -> i32 {','fn set_text(code: i32, ptr: i32, len: i32, mem: &Mem<\'_>) -> i32 {\n    if super::management::config().is_some_and(|c| c.eth_enabled) { return 0; }');
write(path.join(board,'eth.rs'),eth+'\n'+read(path.join(own,'eth_hook.rs')));
let io = read(path.join(src,'src/board/io.rs'));
io = replace(io,'    if let Event::Line(line) = &event {','    if let Event::Line(line) = &event {\n        if line.starts_with("mgmt ") {\n            if from_net { return println!("err local USB only"); }\n            if let Some(ok) = super::management::local_command(line) { return if ok { println!("ok") } else { println!("err provisioning") }; }\n        }\n        if line == "mgmt maintenance" {\n            if from_net { return println!("err local USB only"); }\n            return if super::management::request_maintenance() { println!("ok") } else { println!("err management unavailable") };\n        }\n        if super::management::boot_verifying() { return println!("err candidate health, USB recovery only"); }');
io = replace(io,'    let mut event = Some(event);','    if super::management::boot_verifying() { return; }\n    let mut event = Some(event);');
write(path.join(board,'io.rs'),io);
// serde_json adds other PartialEq implementations; make the staged comparison explicit.
let web = read(path.join(src,'src/board/web.rs'));
const webBefore = '(*raw).method == sys::http_method_HTTP_GET as _';
const webAfter = '(*raw).method == sys::http_method_HTTP_GET as i32';
if (web.includes(webBefore)) web = replace(web,webBefore,webAfter);
else if (web.split(webAfter).length !== 2) throw Error('Unexpected HTTP method comparison');
write(path.join(board,'web.rs'),web);

let defaults = replace(read(path.join(src,'sdkconfig.defaults')),'CONFIG_ESPTOOLPY_FLASHSIZE_4MB=y',`CONFIG_ESPTOOLPY_FLASHSIZE_${layout==='ota8'?8:16}MB=y`);
defaults = replace(defaults,'CONFIG_MQTT_TRANSPORT_SSL=n','CONFIG_MQTT_TRANSPORT_SSL=y');
defaults = replace(defaults,'CONFIG_MBEDTLS_TLS_CLIENT_ONLY=y','CONFIG_MBEDTLS_TLS_SERVER_AND_CLIENT=y\nCONFIG_MBEDTLS_SSL_KEEP_PEER_CERTIFICATE=y\nCONFIG_MBEDTLS_HAVE_TIME_DATE=y');
defaults += `\nCONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y\nCONFIG_PARTITION_TABLE_CUSTOM=y\nCONFIG_PARTITION_TABLE_CUSTOM_FILENAME="${path.join(root,'specs/modular-master-ota/layouts',layout+'.csv').replaceAll('\\','/')}"\n`;
write(path.join(master,'sdkconfig.defaults'),defaults);
console.log(master);
