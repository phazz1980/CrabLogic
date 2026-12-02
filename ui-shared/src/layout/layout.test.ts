// The router compiled to WASM lays the same wires as the Rust tests (specs/canvas-rules, task 13).
import { describe, expect, it } from "vitest";
import { loadLayout, type World } from "./index";
import world from "./pump.world.json";
import routes from "./pump.routes.json";

// Node's fs, without adding @types/node to the package for one test.
const bytes = async (): Promise<BufferSource> => {
  const fs = await import(/* @vite-ignore */ "node:" + "fs");
  return fs.readFileSync(new URL("./crab_layout.wasm", import.meta.url));
};

describe("crab-layout in WASM", () => {
  it("routes pump like Rust does", async () => {
    const layout = await loadLayout(await bytes());
    const out = layout.route(world as unknown as World);
    expect(out.routes).toEqual(routes);
    expect(out.violations).toEqual([]);
  });

  it("moves a block off another one", async () => {
    const layout = await loadLayout(await bytes());
    const w = world as unknown as World;
    const [a, b] = w.blocks;
    const at = layout.freeSpot(w, b.id, [a.rect.x, a.rect.y]);
    expect(at).not.toEqual([a.rect.x, a.rect.y]);
  });
});
