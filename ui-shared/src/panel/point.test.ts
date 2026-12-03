import { describe, expect, it } from "vitest";
import type { PanelHit, SheetItem } from "../api";
import { isDragHit } from "./geometry";
import { deleteTargets, itemIsSelected, selectionOfHit, selectionOfItem } from "./selection";

const point: PanelHit = { what: "point", key: "K1:2>M1:L1", index: 1, x: 40, y: 30 };

describe("break point of a wire", () => {
  it("a hit on a point selects that point, not the wire", () => {
    expect(selectionOfHit(point)).toEqual({ kind: "point", key: "K1:2>M1:L1", index: 1 });
  });

  it("a point is dragged; a wire and a segment are not handles any more", () => {
    expect(isDragHit(point)).toBe(true);
    expect(isDragHit({ what: "wire", key: "K1:2>M1:L1" })).toBe(false);
    expect(isDragHit({ what: "line_row", device: "W1", key: "rows:W1" })).toBe(true);
  });

  it("the marker of the selected point is selected, another point is not", () => {
    const marker = { kind: "point", key: "K1:2>M1:L1", index: 1, ops: [], bbox: [40, 30, 0, 0] } as SheetItem;
    expect(selectionOfItem(marker)).toEqual({ kind: "point", key: "K1:2>M1:L1", index: 1 });
    expect(itemIsSelected(marker, { kind: "point", key: "K1:2>M1:L1", index: 1 })).toBe(true);
    expect(itemIsSelected(marker, { kind: "point", key: "K1:2>M1:L1", index: 0 })).toBe(false);
  });

  it("Delete on a selected point gives that point back, to be removed", () => {
    expect(deleteTargets({ kind: "point", key: "K1:2>M1:L1", index: 1 }, null)).toEqual([
      { kind: "point", key: "K1:2>M1:L1", index: 1 },
    ]);
  });
});
