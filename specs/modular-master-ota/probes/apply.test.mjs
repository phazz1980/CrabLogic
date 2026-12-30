import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.resolve(here, "../../..");
const script = path.join(here, "apply.mjs");
for (const probe of ["web-resource", "sparkplug", "modbus"]) {
  test(probe + " applies once in an independent copy", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "crab-probe-"));
    try {
      const board = path.join(root, "firmware/master-rs/src/board");
      fs.mkdirSync(board, {recursive:true});
      for (const name of ["mod.rs", "web.rs"])
        fs.copyFileSync(path.join(source, "firmware/master-rs/src/board", name), path.join(board, name));
      fs.writeFileSync(path.join(root, ".crab-probe-copy"), "");
      const run = () => spawnSync(process.execPath, [script, root, probe], {encoding:"utf8"});
      const first = run();
      assert.equal(first.status, 0, first.stderr);
      assert.equal(fs.readFileSync(path.join(root, ".crab-probe-applied"), "utf8"), probe);
      assert.notEqual(run().status, 0);
    } finally {
      assert.equal(path.dirname(root), os.tmpdir());
      fs.rmSync(root, {recursive:true, force:true});
    }
  });
}
test("refuses the original source tree", () => {
  const result = spawnSync(process.execPath, [script, source, "modbus"]);
  assert.notEqual(result.status, 0);
});

test("refuses a junction to the original board", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "crab-probe-"));
  try {
    const parent = path.join(root, "firmware/master-rs/src");
    fs.mkdirSync(parent, {recursive:true});
    fs.symlinkSync(path.join(source, "firmware/master-rs/src/board"), path.join(parent, "board"),
      process.platform === "win32" ? "junction" : "dir");
    fs.writeFileSync(path.join(root, ".crab-probe-copy"), "");
    const result = spawnSync(process.execPath, [script, root, "modbus"]);
    assert.notEqual(result.status, 0);
  } finally {
    assert.equal(path.dirname(root), os.tmpdir());
    fs.rmSync(root, {recursive:true, force:true});
  }
});
