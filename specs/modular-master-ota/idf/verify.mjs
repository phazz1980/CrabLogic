import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
const here = path.dirname(fileURLToPath(import.meta.url));
const layouts = path.join(here, "../layouts");
const types = {app: 0, data: 1};
const subs = {nvs: 2, phy: 1, ota: 0, coredump: 3, fat: 0x81, ota_0: 16, ota_1: 17};
function number(s) {
  if (!/^(0x[0-9a-f]+|[0-9]+)$/i.test(s)) throw Error("Invalid number: "+s);
  return Number(s);
}
export function parseCsv(text) {
  return text.split(/\r?\n/).filter(l=>l.trim() && !l.trimStart().startsWith("#")).map(l=>{
    const [label,t,sub,offset,size,flags=""] = l.split(",").map(v=>v.trim());
    if (flags) throw Error("Unexpected flags");
    return {label,type:types[t] ?? number(t),sub:subs[sub] ?? number(sub),offset:number(offset),size:number(size)};
  });
}
export function expected(layout, c6) {
  if (!["ota8","ota16"].includes(layout)) throw Error("Legacy or unknown layout");
  const cap = layout==="ota8" ? 0x800000 : 0x1000000;
  const slot = layout==="ota8" ? 0x280000 : 0x300000;
  const second = 0x10000+slot;
  const data = second+slot;
  const sys = layout==="ota8" ? 0xe0000 : 0x2e0000;
  const crab = data+0x6000+sys;
  const crabSize = layout==="ota8" ? (c6?0x1e9000:0x1fa000) : (c6?0x16f000:0x1e0000);
  const row=(label,type,sub,offset,size)=>({label,type,sub,offset,size});
  const rows=[row("nvs",1,2,0x9000,0x6000),row("phy_init",1,1,0xf000,0x1000),
    row("ota_0",0,16,0x10000,slot),row("ota_1",0,17,second,slot),
    row("otadata",1,0,data,0x2000),row("sysmeta",0x42,0,data+0x2000,0x4000),
    row("sysmod",0x41,0,data+0x6000,sys),row("crabmod",0x40,0,crab,crabSize)];
  if(layout==="ota16") rows.push(row("reserved",0x43,0,crab+crabSize,c6?0x57a000:0x51a000));
  if(c6) rows.push(row("zb_storage",1,0x81,cap-0x21000,0x10000),row("zb_fct",1,0x81,cap-0x11000,0x1000));
  rows.push(row("coredump",1,3,cap-0x10000,0x10000));
  return rows;
}
export function validateCsv(text, layout, c6) {
  const actual = parseCsv(text);
  if (JSON.stringify(actual)!==JSON.stringify(expected(layout,c6))) throw Error("Layout mismatch: "+layout);
  return actual;
}
export function validateBin(bin, rows) {
  let pos=0;
  for (const r of rows) {
    if (bin.readUInt16LE(pos)!==0x50aa || bin[pos+2]!==r.type || bin[pos+3]!==r.sub ||
      bin.readUInt32LE(pos+4)!==r.offset || bin.readUInt32LE(pos+8)!==r.size ||
      bin.subarray(pos+12,pos+28).toString("ascii").replace(/\0.*$/s,"")!==r.label ||
      bin.readUInt32LE(pos+28)!==0) throw Error("Binary partition mismatch: "+r.label);
    pos+=32;
  }
  if (bin.readUInt16LE(pos)!==0xebeb) throw Error("Missing MD5 marker");
  const md5=crypto.createHash("md5").update(bin.subarray(0,pos)).digest();
  if (!md5.equals(bin.subarray(pos+16,pos+32))) throw Error("Partition MD5 mismatch");
  if (bin.subarray(pos+32).some(x=>x!==255)) throw Error("Unexpected partition trailer");
}
export function validateConfig(text, layout) {
  if (!["ota8","ota16"].includes(layout)) throw Error("Legacy or unknown layout");
  const mb=layout==="ota8"?8:16;
  if (!text.includes("CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y") ||
      !text.includes("CONFIG_ESPTOOLPY_FLASHSIZE_"+mb+"MB=y") ||
      !text.includes("layouts/"+layout+".csv")) throw Error("Invalid sdkconfig");
}
export function validateRust(text, layout, c6) {
  const name = layout==="ota8" ? "Ota8" : layout==="ota16" ? "Ota16" : null;
  if (!name) throw Error("Legacy or unknown layout");
  const compact = text.replace(/\s+/g,"");
  const tuple = compact.match(new RegExp("Layout::"+name+"=>\\((0x[0-9a-f]+),(0x[0-9a-f]+),(0x[0-9a-f]+)\\)"));
  const crab = compact.match(new RegExp("\\(Layout::"+name+","+(c6?"true":"false")+"\\)=>(0x[0-9a-f]+)"));
  if (!tuple || !crab) throw Error("Missing Rust layout");
  const rows=expected(layout,c6);
  const slot=rows.find(r=>r.label==="ota_0"), second=rows.find(r=>r.label==="ota_1");
  if (+tuple[1] !== (layout==="ota8"?0x800000:0x1000000) ||
      +tuple[2] !== slot.size || +tuple[3] !== second.offset ||
      +crab[1] !== rows.find(r=>r.label==="crabmod").size) throw Error("Rust geometry mismatch");
  for(const fragment of [
    'lookup(0,16,c"ota_0",0x10000,slot_size)',
    'lookup(0,17,c"ota_1",second,slot_size)',
    'lookup(1,0,c"otadata",second+slot_size,0x2000)',
    'lookup(0x42,0,c"sysmeta",second+slot_size+0x2000,0x4000)',
    'lookup(0x41,0,c"sysmod",second+slot_size+0x6000,',
    'Layout::Ota8=>0xe0000,Layout::Ota16=>0x2e0000',
    'lookup(0x40,0,c"crabmod",crab_addr,crab_size)',
    'letcrab_addr=second+slot_size+0x6000+matchself.layout',
    'lookup(1,2,c"nvs",0x9000,0x6000)',
    'lookup(1,1,c"phy_init",0xf000,0x1000)',
    'lookup(1,3,c"coredump",capacity-0x10000,0x10000)',
    'lookup(1,0x81,c"zb_storage",capacity-0x21000,0x10000)',
    'lookup(1,0x81,c"zb_fct",capacity-0x11000,0x1000)',
    '0x43,0,c"reserved",crab_addr+crab_size,ifc6{0x57a000}else{0x51a000}'
  ]) if (!compact.includes(fragment)) throw Error("Rust check changed: "+fragment);
}
if(process.argv[1] && path.resolve(process.argv[1])===fileURLToPath(import.meta.url)) {
  const rust=fs.readFileSync(path.join(here,"core_flash.rs"),"utf8");
  for (const layout of ["ota8","ota16"]) for (const c6 of [false,true]) {
    const name=layout+(c6?"-c6":"");
    validateCsv(fs.readFileSync(path.join(layouts,name+".csv"),"utf8"),layout,c6);
    validateRust(rust,layout,c6);
    console.log("CSV OK",name);
  }
  if(process.argv[2]) {
    const layout=process.argv[2];
    const rows=expected(layout,false);
    if (process.argv[3] === "--app") {
      const target=path.resolve(here,"../../../.m",layout==="ota8"?"otao":"otax");
      const builds=path.join(target,"riscv32imc-esp-espidf/release/build/esp-idf-sys");
      const configs=fs.readdirSync(builds).map(n=>path.join(builds,n,"out")).filter(p=>fs.existsSync(path.join(p,"sdkconfig")));
      if(configs.length!==1) throw Error("Expected one SDK configuration");
      validateBin(fs.readFileSync(path.join(configs[0],"build/partition_table/partition-table.bin")),rows);
      validateConfig(fs.readFileSync(path.join(configs[0],"sdkconfig"),"utf8"),layout);
      console.log("Application table and sdkconfig OK",layout);
    } else {
      const dir=path.resolve(here,"../../../.m/otab-"+layout);
      validateBin(fs.readFileSync(path.join(dir,"build/partition_table/partition-table.bin")),rows);
      validateConfig(fs.readFileSync(path.join(dir,"sdkconfig"),"utf8"),layout);
      console.log("Boot table and sdkconfig OK",layout);
    }
  }
}
