import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.resolve(here, "../../..");
const root = fs.realpathSync.native(path.resolve(process.argv[2] ?? "."));
if (root.toLowerCase() === fs.realpathSync.native(source).toLowerCase() ||
    !fs.existsSync(path.join(root, ".crab-probe-copy"))) throw Error("Нужна отдельная копия");
for (const probe of ["web-resource", "sparkplug", "modbus"]) {
  const marker = path.join(root, ".crab-probe-applied");
  if (fs.existsSync(marker)) fs.unlinkSync(marker);
  execFileSync(process.execPath, [path.join(here, "apply.mjs"), root, probe], {stdio:"inherit"});
}
