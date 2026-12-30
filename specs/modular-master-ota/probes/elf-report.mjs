import fs from "node:fs";
import path from "node:path";

for (const file of process.argv.slice(2)) {
  const b = fs.readFileSync(file);
  if (b.toString("hex", 0, 6) !== "7f454c460101") throw Error("Expected little-endian ELF32");
  const off = b.readUInt32LE(32), size = b.readUInt16LE(46);
  const count = b.readUInt16LE(48), names = b.readUInt16LE(50);
  function section(i) {
    const p = off + i * size;
    return {name:b.readUInt32LE(p), type:b.readUInt32LE(p+4), offset:b.readUInt32LE(p+16),
      size:b.readUInt32LE(p+20), link:b.readUInt32LE(p+24), entry:b.readUInt32LE(p+36)};
  }
  function string(base, n) {
    const start = base + n;
    return b.toString("utf8", start, b.indexOf(0, start));
  }
  const strings = section(names), result = {}, symbols = [];
  for (let i=0; i<count; i++) {
    const s = section(i), name = string(strings.offset, s.name);
    if ([".dram0.data", ".dram0.bss", ".iram0.text", ".iram0.text_end"].includes(name)) result[name] = s.size;
    if (s.type !== 2 || !s.entry) continue;
    const table = section(s.link);
    for (let p=s.offset; p<s.offset+s.size; p+=s.entry) {
      const sym = string(table.offset, b.readUInt32LE(p));
      if (/board9sparkplug4call|board9sparkplug2SP|board6modbus10start_task|board6modbus5STATE|crab_sparkplug7payload.*6encode/.test(sym))
        symbols.push({name:sym, size:b.readUInt32LE(p+8)});
    }
  }
  console.log(JSON.stringify({file:path.basename(file), sections:result, symbols}, null, 2));
}
