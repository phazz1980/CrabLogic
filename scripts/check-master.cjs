// Check the actual loadable bytes, not strings left in ELF debug sections.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const zlib = require('node:zlib');
const crypto = require('node:crypto');
const [file, chip, version, caps] = process.argv.slice(2);
const elf = fs.readFileSync(file);
assert.equal(elf.subarray(0, 6).toString('hex'), '7f454c460101', chip + ': expected ELF32 LE');
assert.equal(elf.readUInt16LE(18), ['esp32', 'esp32s3'].includes(chip) ? 94 : 243, 'CPU');
assert.ok(caps && version);
const segments = [];
for (let i = 0; i < elf.readUInt16LE(44); i++) {
  const header = elf.readUInt32LE(28) + i * elf.readUInt16LE(42);
  if (elf.readUInt32LE(header) !== 1) continue;
  const offset = elf.readUInt32LE(header + 4);
  segments.push(elf.subarray(offset, offset + elf.readUInt32LE(header + 16)));
}
const adapter = fs.readFileSync(path.join(__dirname, '../crates/crab-blocks/src/esp32_page.js'));
const marker = Buffer.from([31, 139, 8, 0]);
const pages = [];
for (const segment of segments) {
  for (let i = segment.indexOf(marker); i >= 0; i = segment.indexOf(marker, i + 4)) {
    let page;
    try {
      const options = { maxOutputLength: 1024 * 1024 };
      const raw = zlib.inflateRawSync(segment.subarray(i + 10), { ...options, info: true });
      page = zlib.gunzipSync(segment.subarray(i, i + 10 + raw.engine.bytesWritten + 8), options);
    } catch { continue; }
    if (page.includes('<title>CrabLogic</title>')) pages.push(page);
  }
}
assert.equal(pages.length, 1, chip + ': expected one device page');
assert.ok(pages[0].includes(Buffer.concat([adapter, Buffer.from('</script></body></html>')])), chip + ': outdated adapter');
const baseCaps = chip === 'esp32c6' ? caps.replace(/,aot$/, '') : caps;
assert.ok(baseCaps && segments.some(s => s.includes(baseCaps)), chip + ': wrong chip or capabilities');
if (chip === 'esp32c6') {
  assert.ok(elf.includes('crab_wamr_c6_xip_available') && segments.some(s => s.includes(',aot')),
    'esp32c6: expected the AOT-enabled master');
}
assert.ok(!segments.some(s => s.includes('profile start')), chip + ': profiling firmware is not a release');
assert.ok(segments.some(s => s.includes(version)), chip + ': wrong version');
assert.ok(segments.some(s => s.includes('caps=us,bus,text,scope_stream,scope_mask,watch_mask,rate')), chip + ': outdated debug protocol (rebuild master and editor together)');
console.log(chip, 'adapter SHA256', crypto.createHash('sha256').update(adapter).digest('hex'));
