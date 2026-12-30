import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const layout = process.argv[2];
if (!["ota8", "ota16"].includes(layout)) throw Error("Укажите ota8 или ota16");
const stage = path.join(root, ".m", layout === "ota8" ? "otap" : "otap16");
const master = path.join(stage, "firmware", "master-rs");
const src = path.join(root, "firmware", "master-rs");
const marker = path.join(stage, ".crab-ota-probe");
if (!fs.existsSync(stage)) {
  fs.mkdirSync(path.dirname(master), {recursive:true});
  fs.writeFileSync(marker, "OTA build probe");
  fs.cpSync(src, master, {recursive:true, filter:p=>![".deps","target"].includes(path.basename(p))});
  for (const [dest, source] of [[path.join(master,".deps"),path.join(src,".deps")],
    ...["crates","experiments",".embuild"].map(n=>[path.join(stage,n),path.join(root,n)])])
    fs.symlinkSync(source,dest,"junction");
}
if (!fs.existsSync(marker) || fs.realpathSync(master).toLowerCase() !== master.toLowerCase()) throw Error("Недопустимый staging");
const write = (p,t)=>{
  const parent = fs.realpathSync(path.dirname(p));
  if (!parent.toLowerCase().startsWith(master.toLowerCase()+path.sep) && parent.toLowerCase() !== master.toLowerCase())
    throw Error("Запись вне staging");
  if (fs.existsSync(p) && fs.realpathSync(p).toLowerCase() !== p.toLowerCase()) throw Error("Недопустимая ссылка");
  if (!fs.existsSync(p) || fs.readFileSync(p,"utf8") !== t) fs.writeFileSync(p,t);
};
const read = p=>fs.readFileSync(p,"utf8").replace(/\r\n/g,"\n");
const replaceOnce = (s, from, to)=>{
  if (s.split(from).length !== 2) throw Error("Неоднозначная замена: "+from);
  return s.replace(from,to);
};
let cargo = read(path.join(src,"Cargo.toml"));
cargo = replaceOnce(cargo,'[dependencies]\n','[dependencies]\ncrab-update = { path = "../../crates/crab-update" }\ncrc32fast = "1"\n');
write(path.join(master,"Cargo.toml"),cargo);
write(path.join(master,"Cargo.lock"),read(path.join(root,"specs/modular-master-ota/idf/master-Cargo.lock")));
let main = read(path.join(src,"src","main.rs"));
main = replaceOnce(main,'#[cfg(target_os = "espidf")]\nmod board;', '#[cfg(target_os = "espidf")]\nmod board;\n#[cfg(target_os = "espidf")]\n#[allow(dead_code)]\nmod core_flash;\n#[cfg(target_os = "espidf")]\n#[allow(dead_code)]\nmod usb_bridge;');
main = replaceOnce(main,'fn main() {\n    board::main();', 'fn main() {\n    // Keep all adapter methods linked in this isolated build.\n    core_flash::link_probe();\n    board::main();');
write(path.join(master,"src","main.rs"),main);
write(path.join(master,"src","core_flash.rs"),read(path.join(root,"specs/modular-master-ota/idf/core_flash.rs")));
write(path.join(master,"src","journal.rs"),read(path.join(root,"specs/modular-master-ota/idf/journal.rs")));
write(path.join(master,"src","usb_bridge.rs"),read(path.join(root,"specs/modular-master-ota/idf/usb_bridge.rs")));
// serde_json introduces another PartialEq implementation for i32.
// Preserve the original comparison with an explicit cast in the staged copy.
const web = read(path.join(src,"src","board","web.rs"));
write(path.join(master,"src","board","web.rs"),replaceOnce(web,
  "(*raw).method == sys::http_method_HTTP_GET as _",
  "(*raw).method == sys::http_method_HTTP_GET as i32"));
const csv = path.join(root,"specs","modular-master-ota","layouts",layout+".csv");
let defaults = replaceOnce(read(path.join(src,"sdkconfig.defaults")),"CONFIG_ESPTOOLPY_FLASHSIZE_4MB=y", "CONFIG_ESPTOOLPY_FLASHSIZE_"+(layout==="ota8"?"8":"16")+"MB=y");
defaults += '\nCONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y\nCONFIG_PARTITION_TABLE_CUSTOM=y\nCONFIG_PARTITION_TABLE_CUSTOM_FILENAME="'+csv.replaceAll("\\","/")+'"\n';
write(path.join(master,"sdkconfig.defaults"),defaults);
console.log(master);
