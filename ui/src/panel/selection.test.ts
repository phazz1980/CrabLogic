import { describe, expect, it } from "vitest";
import { itemIsSelected, selectionOfItem } from "@/panel/selection";
import type { SheetItem } from "@/api";

const label = (key: string): SheetItem => ({ kind: "label", key, ops: [], bbox: [0, 0, 1, 1] }) as SheetItem;

describe("selection of a free text", () => {
  it("a label under the key text:<id> is the text", () => {
    expect(selectionOfItem(label("text:7"))).toEqual({ kind: "text", id: 7 });
    expect(itemIsSelected(label("text:7"), { kind: "text", id: 7 })).toBe(true);
  });

  it("a wire label keeps its own selection", () => {
    expect(selectionOfItem(label("K1.1"))).toEqual({ kind: "label", key: "K1.1" });
  });
});
