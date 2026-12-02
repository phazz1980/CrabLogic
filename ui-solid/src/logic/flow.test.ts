import { expect, test } from "vitest";
import { mockLogicView } from "@crab/shared/logic/mock";
import type { LogicView } from "@crab/shared/api";
import { buildEdges, buildNodes, edgePath, firstSheet, splitRef } from "./flow";

test("nodes are the blocks of the sheet shown", () => {
  const view = mockLogicView();
  const sheet = firstSheet(view);
  const expected = view.blocks.filter((b) => b.sheet === sheet).length;
  expect(buildNodes(view, sheet)).toHaveLength(expected);
  expect(expected).toBeGreaterThan(0);
});

test("every edge joins nodes of the same sheet and ids are unique", () => {
  const view = mockLogicView();
  const sheet = firstSheet(view);
  const ids = new Set(buildNodes(view, sheet).map((n) => n.id));
  const edges = buildEdges(view, sheet);
  for (const e of edges) {
    expect(ids.has(e.source)).toBe(true);
    expect(ids.has(e.target)).toBe(true);
  }
  expect(new Set(edges.map((e) => e.id)).size).toBe(edges.length);
});

test("splitRef splits at the first dot", () => {
  expect(splitRef("pump.run")).toEqual(["pump", "run"]);
  expect(splitRef("alone")).toEqual(["alone", ""]);
});

const routed: LogicView = {
  sheets: [],
  blocks: [
    { id: "a", kind: "not", label: "a", group: "", shape: "box", sheet: 1, x: 0, y: 0, w: 60, h: 60,
      inputs: [], outputs: [{ name: "out", label: "", ty: "bool", inverted: false }], note: null, order: 1 },
    { id: "b", kind: "not", label: "b", group: "", shape: "box", sheet: 1, x: 200, y: 0, w: 60, h: 60,
      inputs: [{ name: "in", label: "", ty: "bool", inverted: false, value: null }], outputs: [], note: null, order: 2 },
    { id: "c", kind: "not", label: "c", group: "", shape: "box", sheet: 1, x: 200, y: 200, w: 60, h: 60,
      inputs: [{ name: "in", label: "", ty: "bool", inverted: false, value: null }], outputs: [], note: null, order: 3 },
  ],
  links: [
    { from: "a.out", to: "b.in", ty: "bool" },
    { from: "a.out", to: "c.in", ty: "bool" },
  ],
  routes: [{
    from: "a.out", sheet: 1, segments: [], junctions: [[100, 30]], broken: ["c.in"],
    branches: [{ to: "b.in", points: [[60, 30], [200, 30]] }],
  }],
};

test("a routed link carries its own wire, an unrouted one is marked broken", () => {
  const edges = buildEdges(routed, 1);
  const b = edges.find((e) => e.id === "b.in")!;
  const c = edges.find((e) => e.id === "c.in")!;
  expect(b.type).toBe("route");
  expect(b.data).toMatchObject({ points: [[60, 30], [200, 30]], broken: false });
  expect(c.data).toMatchObject({ broken: true, from: "a.out", to: "c.in" });
});

test("the wire follows the laid points while the ends are in place", () => {
  const pts: [number, number][] = [[60, 30], [100, 30], [100, 230], [200, 230]];
  expect(edgePath(pts, [60, 30], [200, 230])).toBe("M60 30L100 30L100 230L200 230");
});

test("a dragged block gets a plain right-angle wire until the drop", () => {
  expect(edgePath([[60, 30], [200, 30]], [80, 30], [200, 50])).toBe("M80 30L140 30L140 50L200 50");
  expect(edgePath(undefined, [0, 0], [100, 40])).toBe("M0 0L50 0L50 40L100 40");
  // The output moved: the old wire is not drawn from a place where nothing is.
  expect(edgePath([[60, 30], [200, 30]], [60, 50], [200, 30])).toBe("M60 50L130 50L130 30L200 30");
  // A branch keeps its wire from the trunk while its input stays.
  expect(edgePath([[100, 30], [100, 230], [200, 230]], [60, 30], [200, 230], true)).toBe(
    "M100 30L100 230L200 230",
  );
});
