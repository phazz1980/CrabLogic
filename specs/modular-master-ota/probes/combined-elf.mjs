import fs from "node:fs";
import path from "node:path";
for (const file of process.argv.slice(2)) {
  const b = fs.readFileSync(file);
  if (b.toString("hex", 0, 6) !== "7f454c460101") throw Error("Expected little-endian ELF32");
  const base = b.readUInt32LE(32), stride = b.readUInt16LE(46), count = b.readUInt16LE(48);
  const section = i => {
    const p = base + stride * i;
    return {name:b.readUInt32LE(p), type:b.readUInt32LE(p+4), flags:b.readUInt32LE(p+8),
      offset:b.readUInt32LE(p+16), size:b.readUInt32LE(p+20), link:b.readUInt32LE(p+24), entry:b.readUInt32LE(p+36)};
  };
  const strings = section(b.readUInt16LE(50));
  const str = (offset, n) => { const start = offset+n; return b.toString("utf8",start,b.indexOf(0,start)); };
  const sections = [], symbols = [];
  for (let i=0;i<count;i++) {
    const s=section(i), name=str(strings.offset,s.name);
    if ((s.flags & 2) && s.size) sections.push({name,bytes:s.size});
    if (s.type !== 2 || !s.entry) continue;
    const names=section(s.link);
    for(let p=s.offset;p<s.offset+s.size;p+=s.entry) {
      const size=b.readUInt32LE(p+8), type=b[p+12]&15, index=b.readUInt16LE(p+14);
      if (size && index && (type===1 || type===2)) symbols.push({name:str(names.offset,b.readUInt32LE(p)),bytes:size});
    }
  }
  console.log(JSON.stringify({file:path.basename(file),sections:sections.sort((a,b)=>b.bytes-a.bytes),
    largestSymbols:symbols.sort((a,b)=>b.bytes-a.bytes).slice(0,30)},null,2));
}
