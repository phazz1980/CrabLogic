// Builds crab-layout for the browser canvas and puts it next to its loader (specs/canvas-rules).
import { execFileSync } from "node:child_process";
import { copyFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
execFileSync(
  "cargo",
  ["build", "--target", "wasm32-unknown-unknown", "--release", "-p", "crab-layout"],
  { cwd: root, stdio: "inherit" },
);
copyFileSync(
  `${root}target/wasm32-unknown-unknown/release/crab_layout.wasm`,
  `${root}ui-shared/src/layout/crab_layout.wasm`,
);
