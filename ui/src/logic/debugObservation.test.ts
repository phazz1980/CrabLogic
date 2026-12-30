import { describe, expect, it } from "vitest";
import type { ViewBlock, ViewLink } from "@crab/shared/api";
import { observationPorts } from "./debugObservation";

const block = (id: string, sheet: number, outputs: string[]) =>
  ({id, sheet, outputs: outputs.map(name => ({name}))}) as ViewBlock;
const link = (from: string, to: string) => ({from, to, ty: "bool"}) as ViewLink;
const view = {
  blocks: [block("a", 1, ["out", "extra"]), block("b", 2, ["out"]), block("c", 2, ["out"]), block("z", 1, ["out"])],
  links: [link("a.out", "b.in"), link("a.out", "b.in2"), link("b.out", "c.in"), link("c.out", "z.in")],
};
describe("observationPorts", () => {
  it("observes only the selected block plus its immediate incoming and outgoing signals", () => {
    expect(observationPorts(view, "point", 2, new Set(["b"]), new Set())).toEqual(["a.out", "b.out"]);
  });
  it("deduplicates multiple links, includes cross-sheet sources and keeps explicit signals", () => {
    expect(observationPorts(view, "point", 2, new Set(["b"]), new Set(["a.out", "z.out"]))).toEqual(["a.out", "b.out", "z.out"]);
    expect(observationPorts(view, "sheet", 2, new Set(), new Set())).toEqual(["a.out", "b.out", "c.out"]);
    expect(observationPorts(view, "sheet", 1, new Set(), new Set())).toEqual(["a.extra", "a.out", "c.out", "z.out"]);
  });
  it("distinguishes no selected channels from full observation", () => {
    expect(observationPorts(view, "point", 2, new Set(), new Set())).toEqual([]);
    expect(observationPorts(view, "all", 2, new Set(), new Set())).toBeNull();
  });
});
