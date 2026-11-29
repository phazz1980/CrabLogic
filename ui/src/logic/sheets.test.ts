import { describe, expect, it } from "vitest";
import type { SheetInfo, ViewBlock } from "@/api";
import { neighbour, nextSheet, sheetHasContent, sheetNumbers, swapExtra, tabLabel } from "@/logic/sheets";

const block = (id: string, sheet: number): ViewBlock => ({ id, sheet, x: 0, y: 0, w: 80, h: 40 }) as ViewBlock;
const info = (number: number, over: Partial<SheetInfo> = {}): SheetInfo => ({
  number,
  title: `Лист ${number}`,
  name: "",
  comment: "",
  background: false,
  disabled: false,
  ...over,
});

describe("sheet tabs", () => {
  it("lists sheet 1, the project's sheets and the new empty ones", () => {
    expect(sheetNumbers([info(3)], [block("a", 2)], [5])).toEqual([1, 2, 3, 5]);
  });

  it("numbers a new sheet after the last and moves empty sheets with a swap", () => {
    expect(nextSheet([1, 2, 5])).toBe(6);
    expect(nextSheet([])).toBe(1);
    expect(swapExtra([3, 7], 3, 2)).toEqual([2, 7]);
  });

  it("finds the neighbour tab", () => {
    expect(neighbour([1, 2, 5], 2, 1)).toBe(5);
    expect(neighbour([1, 2, 5], 1, -1)).toBeUndefined();
    expect(neighbour([1, 2, 5], 9, 1)).toBeUndefined();
  });

  it("asks before deleting only a sheet with blocks or settings", () => {
    expect(sheetHasContent(2, [], [block("a", 2)])).toBe(true);
    expect(sheetHasContent(2, [info(2)], [])).toBe(false);
    expect(sheetHasContent(2, [info(2, { name: "Аварии" })], [])).toBe(true);
    expect(sheetHasContent(2, [info(2, { disabled: true })], [])).toBe(true);
  });

  it("shows the number and the name on a tab", () => {
    expect(tabLabel(2, info(2, { name: "Аварии" }))).toBe("2 · Аварии");
    expect(tabLabel(3, undefined)).toBe("3");
  });
});
