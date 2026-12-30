import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const stage = path.join(root, ".m", "c6p");
const master = path.join(stage, "firmware", "master-rs");
const original = path.join(root, "firmware", "master-rs");
const marker = path.join(stage, ".crab-c6-probe");
const mode = process.argv[2];
if (!["init", "full", "off"].includes(mode)) throw Error("Режим init, full или off");
if (mode === "init") {
  if (fs.existsSync(stage)) throw Error("Каталог staging уже существует");
  fs.mkdirSync(path.dirname(master), { recursive: true });
  fs.writeFileSync(marker, "C6 application probe");
  fs.cpSync(original, master, { recursive: true, filter: src => ![".deps", "target"].includes(path.basename(src)) });
  for (const [dest, src] of [
    [path.join(master, ".deps"), path.join(original, ".deps")],
    ...["crates", "experiments", ".embuild"].map(n => [path.join(stage, n), path.join(root, n)])
  ]) fs.symlinkSync(src, dest, "junction");
  process.exit(0);
}
if (!fs.existsSync(marker) || fs.realpathSync(master).toLowerCase() !== master.toLowerCase())
  throw Error("Нет отдельного staging");
const board = path.join(master, "src", "board");
const sourceBoard = path.join(original, "src", "board");
if (fs.realpathSync(board).toLowerCase() !== board.toLowerCase()) throw Error("Недопустимая ссылка");
for (const name of ["mod.rs", "devices.rs", "notes.rs"]) {
  const target = path.join(board, name);
  if (fs.realpathSync(target).toLowerCase() !== target.toLowerCase()) throw Error("Недопустимая ссылка");
  let text = fs.readFileSync(path.join(sourceBoard, name), "utf8").replace(/\r\n/g, "\n");
  const replace = (from, to) => {
    if (text.split(from).length !== 2) throw Error("Неоднозначный фрагмент " + name);
    text = text.replace(from, to);
  };
  if (mode === "off" && name === "mod.rs") {
    replace('#[cfg(all(chip = "esp32c6", feature = "zigbee-rs"))]\npub mod zigbee_rs;',
      '#[cfg(any())]\npub mod zigbee_rs;');
    replace(",zigbee,zbvirtual1,zbvirtual2,zbjoin60,zbreset1,", ",");
  }
  if (mode === "off" && name === "devices.rs") {
    const start = text.indexOf('#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs")))]');
    const end = text.indexOf("/// Pins a module may drive", start);
    if (start < 0 || end < 0) throw Error("Не найден zigbee_call");
    text = text.slice(0, start) + '#[cfg(chip = "esp32c6")]\nfn zigbee_call(_: i32, _: i32, _: i32, _: i32) -> i32 { 0 }\n\n' + text.slice(end);
    const a = text.indexOf("    fn stop_zigbee_pairing(&mut self) {");
    const b = text.indexOf("\n    /// The calls", a);
    if (a < 0 || b < 0) throw Error("Не найден stop_zigbee_pairing");
    text = text.slice(0, a) + "    fn stop_zigbee_pairing(&mut self) { self.owns_zigbee_window = false; }\n" + text.slice(b);
  }
  if (mode === "off" && name === "notes.rs") {
    const cfg = '#[cfg(chip = "esp32c6")]';
    if (text.split(cfg).length !== 6) throw Error("Неожиданные условия журнала");
    text = text.replaceAll(cfg, "#[cfg(any())]");
  }
  fs.writeFileSync(target, text);
}
console.log("Вариант", mode, master);
