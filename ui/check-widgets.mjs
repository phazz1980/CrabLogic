import { readFileSync, readdirSync } from "node:fs";
import { runInNewContext } from "node:vm";

const root = new URL("../", import.meta.url);
const read = (file) => readFileSync(new URL(file, root), "utf8");
// Load the embedded registry directly, so an outdated JSON export cannot hide changes.
const context = {};
context.window = context;
for (const name of ["core", "widgets"]) {
  const file = "crates/crab-web/src/dashbord/src/" + name + ".js";
  runInNewContext(read(file), context, { filename: file });
}
const { CL } = context;
const widgets = new Set(CL.getManifests().map((m) => m.type));
const blocks = readdirSync(new URL("library/", root), { withFileTypes: true })
  .filter((entry) => entry.isDirectory() && entry.name.startsWith("web_") && entry.name !== "web_ui")
  .map(({ name }) => {
    const type = read("library/" + name + "/block.toml").match(/^type\s*=\s*"([^"]+)"/m)?.[1];
    if (type !== name) throw new Error("Проверьте тип блока в library/" + name);
    return type;
  });
const family = read("crates/crab-core/src/widget_blocks.rs").split("pub const WEB_WIDGETS")[1].split("];")[0];
const listed = new Set([...family.matchAll(/"(web_\w+)"/g)].map((m) => m[1]));
const errors = [];
for (const type of widgets) {
  if (!blocks.some((b) => CL.resolveType(b) === type)) errors.push("Нет блока для виджета " + type);
}
for (const block of blocks) {
  if (!widgets.has(CL.resolveType(block))) errors.push("Нет виджета для блока " + block);
  if (block !== "web_net" && !listed.has(block)) errors.push("В WEB_WIDGETS отсутствует " + block);
}
for (const block of listed) {
  if (!blocks.includes(block)) errors.push("В библиотеке отсутствует " + block);
}
if (errors.length) {
  console.error(errors.join("\n"));
  if (!process.argv.includes("--warn")) process.exitCode = 1;
} else {
  console.log("CrabDashbord и CrabLogic согласованы. Виджетов — " + widgets.size);
}
