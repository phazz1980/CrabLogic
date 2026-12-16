import { beforeEach, describe, expect, it } from "vitest";
import {
  blockSize,
  mockBench,
  mockBlockInfo,
  mockCanUndo,
  mockCommand,
  mockLogicView,
  mockUndo,
  resetMockLogic,
} from "./mock";

describe("mock logic", () => {
  beforeEach(() => resetMockLogic());

  it("creates and renames variables whose names start with a digit", () => {
    expect(mockCommand("set_variable", { name: "4ор", type: "int", init: 0 }).changed).toBe(true);
    expect(mockCommand("set_variable", { name: "4ор", rename_to: "5 насос", type: "int", init: 0 }).changed).toBe(true);
    expect(() => mockCommand("set_variable", { name: "7\u0000x", type: "int" })).toThrow();
  });

  it("shows the pump example: five blocks on sheet 1 and four links", () => {
    const view = mockLogicView();
    expect(view.blocks.filter((b) => b.sheet === 1).map((b) => b.id)).toEqual(["sensor", "pressure", "low", "delay", "pump"]);
    expect(view.links).toHaveLength(4);
    expect(view.sheets[0]).toMatchObject({ number: 1, title: "Насос", name: "Насос" });
  });

  it("takes the constant of the compare block from the example", () => {
    const low = mockLogicView().blocks.find((b) => b.id === "low");
    expect(low?.inputs.find((p) => p.name === "b")?.value).toBe("2.0");
  });

  it("connects a new link and shows it in logic_view, then undoes it", () => {
    mockCommand("connect", { from: "sensor.out", to: "low.b" });
    const linked = mockLogicView().links.find((l) => l.to === "low.b");
    expect(linked).toEqual({ from: "sensor.out", to: "low.b", ty: "float" });

    expect(mockCanUndo()).toBe(true);
    expect(mockUndo()).toBe(true);
    expect(mockLogicView().links.some((l) => l.to === "low.b")).toBe(false);
  });

  it("refuses a link between incompatible types and keeps the logic", () => {
    expect(() => mockCommand("connect", { from: "low.out", to: "pressure.in" })).toThrow(
      /Несовместимые типы/,
    );
    expect(mockLogicView().links).toHaveLength(4);
  });

  it("adds, moves and removes blocks", () => {
    const added = mockCommand("add_block", { type: "and", sheet: 1, x: 100, y: 200 });
    const id = added.result as string;
    mockCommand("move_block", { id, x: 120, y: 240, sheet: 1 });
    const block = mockLogicView().blocks.find((b) => b.id === id);
    expect(block?.x).toBe(120);
    expect(block?.y).toBe(240);

    mockCommand("remove_block", { id });
    expect(mockLogicView().blocks.some((b) => b.id === id)).toBe(false);
  });

  it("sets a parameter and reads it back in block_info", () => {
    mockCommand("set_params", { id: "delay", params: { time: "7s" } });
    const info = mockBlockInfo("delay");
    expect(info.params.find((p) => p.name === "time")?.value).toBe("7s");
  });

  it("returns the library without changing the logic", () => {
    const outcome = mockCommand("list_block_types", {});
    expect(outcome.changed).toBe(false);
    expect((outcome.result as unknown[]).length).toBeGreaterThanOrEqual(15);
  });
});

describe("block size", () => {
  it("rounds up to the grid (64 becomes 70, as in the editor) and is 20 + rows * 20 + 10 high", () => {
    const size = blockSize("&", [{ name: "a", label: "a", ty: "bool", inverted: false }], [], "box");
    expect(size.w).toBe(70);
    expect(size.h).toBe(20 + 20 + 10);
  });
});

describe("mock sheets", () => {
  it("names, swaps and deletes sheets with undo", () => {
    resetMockLogic();
    mockCommand("sheet_edit", { action: "set_info", number: 1, name: "Главная", comment: "к", background: true, disabled: false });
    expect(mockLogicView().sheets[0]).toMatchObject({ name: "Главная", comment: "к", background: true });
    mockCommand("sheet_edit", { action: "swap", a: 1, b: 2 });
    expect(mockLogicView().blocks.find((b) => b.id === "pump")?.sheet).toBe(2);
    mockCommand("sheet_edit", { action: "delete", number: 2 });
    expect(mockLogicView().blocks.some((b) => b.id === "pump")).toBe(false);
    mockUndo();
    expect(mockLogicView().blocks.some((b) => b.id === "pump")).toBe(true);
    resetMockLogic();
  });
});

describe("mock benchmark", () => {
  it("builds 200 blocks on sheet 1 with valid, unique links", () => {
    mockBench(200);
    const view = mockLogicView();
    expect(view.blocks.filter((b) => b.sheet === 1)).toHaveLength(200);
    expect(view.blocks.every((b) => b.sheet === 1)).toBe(true);
    expect(view.links.length).toBeGreaterThanOrEqual(150);

    const blockIds = new Set(view.blocks.map((b) => b.id));
    const inputs = new Set<string>();
    for (const link of view.links) {
      const [fromId, fromPort] = link.from.split(".");
      const [toId, toPort] = link.to.split(".");
      expect(blockIds.has(fromId)).toBe(true);
      expect(blockIds.has(toId)).toBe(true);
      expect(view.blocks.find((b) => b.id === fromId)?.outputs.some((p) => p.name === fromPort)).toBe(true);
      expect(view.blocks.find((b) => b.id === toId)?.inputs.some((p) => p.name === toPort)).toBe(true);
      expect(inputs.has(link.to)).toBe(false);
      inputs.add(link.to);
    }
    resetMockLogic();
  });
});
