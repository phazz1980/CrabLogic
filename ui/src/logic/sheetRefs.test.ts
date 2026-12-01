import { describe, expect, it } from "vitest";
import type { LogicView, ViewBlock, ViewPort } from "@crab/shared/api";
import { crossSheetRefs, linkCandidates, refInput, refLabel } from "@/logic/sheetRefs";

const block = (id: string, sheet: number): ViewBlock => ({ id, sheet }) as ViewBlock;

describe("cross-sheet links", () => {
  it("marks both ends of a link between sheets and skips links on one sheet", () => {
    const view = {
      sheets: [],
      blocks: [block("a", 1), block("b", 1), block("c", 2)],
      links: [
        { from: "a.out", to: "b.in", ty: "bool" },
        { from: "a.out", to: "c.x", ty: "bool" },
      ],
    } as unknown as LogicView;
    const refs = crossSheetRefs(view);
    expect(refs.get("a")).toEqual([{ port: "out", side: "out", sheet: 2, block: "c", peer: "c.x" }]);
    expect(refs.get("c")).toEqual([{ port: "x", side: "in", sheet: 1, block: "a", peer: "a.out" }]);
    expect(refs.has("b")).toBe(false);
    expect(refInput("a", refs.get("a")![0])).toBe("c.x");
    expect(refInput("c", refs.get("c")![0])).toBe("c.x");
  });

  it("marks a link to a page widget with its view and caption", () => {
    const view = {
      sheets: [],
      blocks: [block("level", 1), block("pump", 1)],
      links: [],
      page_refs: [
        { block: "level", port: "out", side: "out", widget: "bar", peer: "bar.in", caption: "Уровень", page: "web" },
        { block: "pump", port: "en", side: "in", widget: "sw", peer: "sw.out", caption: "sw", page: "web" },
      ],
    } as unknown as LogicView;
    const refs = crossSheetRefs(view);
    const out = refs.get("level")![0];
    expect(refLabel(out)).toBe("→ Веб: Уровень");
    expect(refInput("level", out)).toBe("bar.in");
    const inp = refs.get("pump")![0];
    expect(refLabel(inp)).toBe("Веб: sw →");
    expect(refInput("pump", inp)).toBe("pump.en");
  });
});

describe("link candidates", () => {
  const p = (name: string, ty: ViewPort["ty"]): ViewPort => ({ name, label: name, ty, inverted: false });
  const view = {
    sheets: [],
    blocks: [
      { id: "a", sheet: 1, inputs: [], outputs: [p("out", "bool")] },
      { id: "b", sheet: 1, inputs: [p("in", "bool")], outputs: [] },
      { id: "c", sheet: 2, inputs: [p("x", "bool"), p("n", "int"), p("v", "any")], outputs: [p("q", "bool")] },
    ],
    links: [{ from: "q.zz", to: "c.x", ty: "bool" }],
  } as unknown as LogicView;

  it("offers inputs of other sheets that fit an output, with the link they have", () => {
    expect(linkCandidates(view, "a", p("out", "bool"), "out")).toEqual([
      { sheet: 2, block: "c", ref: "c.x", label: "x", ty: "bool", linked: "q.zz" },
      { sheet: 2, block: "c", ref: "c.v", label: "v", ty: "any", linked: undefined },
    ]);
  });

  it("offers outputs of other sheets for an input", () => {
    expect(linkCandidates(view, "b", p("in", "bool"), "in").map((c) => c.ref)).toEqual(["c.q"]);
  });
});
