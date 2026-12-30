import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const [copy, probe] = process.argv.slice(2);
const source = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const real = p => fs.realpathSync.native(p);
const same = (a, b) => a.toLowerCase() === b.toLowerCase();
const root = real(path.resolve(copy ?? "."));
if (!copy || same(root, real(source)) || !fs.existsSync(path.join(root, ".crab-probe-copy")))
  throw Error("Нужна отдельная копия с маркером .crab-probe-copy");
if (!["web-resource", "sparkplug", "modbus"].includes(probe)) throw Error("Неизвестный вариант");
if (fs.existsSync(path.join(root, ".crab-probe-applied"))) throw Error("Вариант уже применён");
const board = path.join(root, "firmware/master-rs/src/board");
const sourceBoard = real(path.join(source, "firmware/master-rs/src/board"));
const actualBoard = real(board);
if (same(sourceBoard, actualBoard) || !same(actualBoard, path.join(root, "firmware/master-rs/src/board")))
  throw Error("Каталог платы должен принадлежать отдельной копии без junction");
for (const name of ["mod.rs", "web.rs", "probe_modbus.rs", "probe_sparkplug.rs"]) {
  const file = path.join(board, name);
  if (fs.existsSync(file) && !same(real(file), file)) throw Error("Недопустимая ссылка " + file);
}
function replace(name, old, replacement) {
  const file = path.join(board, name);
  const text = fs.readFileSync(file, "utf8");
  if (text.split(old).length !== 2) throw Error("Неоднозначная версия " + file);
  fs.writeFileSync(file, text.replace(old, replacement));
}
if (probe === "web-resource") {
  replace("web.rs", 'const PAGE_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/device_page.html.gz"));',
    'const PAGE_GZ: &[u8] = &[];');
} else if (probe === "modbus") {
  replace("mod.rs", "mod modbus;", '#[path = "probe_modbus.rs"]\nmod modbus;');
  fs.writeFileSync(path.join(board, "probe_modbus.rs"),
    "pub fn call(_: i32, _: i32, _: i32, _: i32, _: i32) -> i32 { 0 }\n");
} else {
  replace("mod.rs", "mod sparkplug;", '#[path = "probe_sparkplug.rs"]\nmod sparkplug;');
  fs.writeFileSync(path.join(board, "probe_sparkplug.rs"), `
use crab_kernel::host::Mem;
use esp_idf_svc::mqtt::client::EspMqttClient;
pub(super) struct Session;
impl Session {
    pub(super) fn new() -> Self { Self }
    pub(super) fn will(&mut self) -> Option<(String, Vec<u8>)> { None }
    pub(super) fn track(&mut self, _: bool) -> bool { false }
    pub(super) fn ended(&mut self) {}
    pub(super) fn poll(&mut self, _: &mut EspMqttClient<'static>, _: bool) {}
}
pub(super) fn release(token: &mut u32) { *token = 0; }
pub fn call(_: &mut u32, _: i32, _: i32, _: i32, _: i32, _: &mut Mem<'_>) -> i32 { 0 }
pub(super) fn disconnect_commands() {}
pub(super) fn on_command(_: &[u8], _: &[u8]) {}
pub(super) fn dump(_: u64) {}
`);
}
fs.writeFileSync(path.join(root, ".crab-probe-applied"), probe);
console.log("Контрольный вариант:", probe, root);
