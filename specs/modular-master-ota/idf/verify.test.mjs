import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { expected, validateCsv, validateBin, validateConfig, validateRust } from "./verify.mjs";
test("reject legacy and wrong geometry",()=>{
  assert.throws(()=>expected("legacy4",false));
  const csv=fs.readFileSync(new URL("../layouts/ota8.csv",import.meta.url),"utf8");
  assert.throws(()=>validateCsv(csv,"ota16",false));
  assert.throws(()=>validateCsv(csv.replace("0x290000","0x10000"),"ota8",false));
});
test("reject missing rollback and wrong capacity",()=>{
  assert.throws(()=>validateConfig("CONFIG_ESPTOOLPY_FLASHSIZE_8MB=y layouts/ota8.csv","ota8"));
  assert.throws(()=>validateConfig("CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y CONFIG_ESPTOOLPY_FLASHSIZE_8MB=y layouts/ota8.csv","ota16"));
});
test("reject corrupted partition table",()=>assert.throws(()=>validateBin(Buffer.alloc(4096),expected("ota8",false))));
test("reject changed Rust slot geometry",()=>{
  const rust=fs.readFileSync(new URL("./core_flash.rs",import.meta.url),"utf8");
  validateRust(rust,"ota8",false);
  assert.throws(()=>validateRust(rust.replace("0x280000","0x260000"),"ota8",false));
});
