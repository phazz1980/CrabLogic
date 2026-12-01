import { beforeEach, describe, expect, it } from "vitest";
import type { SheetItem } from "@/api";
import { mockPanelGroup, mockPanelLayoutEdit, mockPanelSheet, resetPanelMock } from "@/panel/mock";
import { frameStarts } from "@/panel/geometry";
import { deleteTargets, itemInGroup, nudgeKeys } from "@/panel/selection";

beforeEach(() => resetPanelMock());

const item = (over: Partial<SheetItem>): SheetItem => ({ kind: "symbol", ops: [], bbox: [0, 0, 10, 10], ...over });

describe("frame start", () => {
  it("starts on the left button over empty sheet area", () => {
    expect(frameStarts(0, true, false)).toBe(true);
  });

  it("does not start over an element, with Shift over an element, or with the other buttons", () => {
    expect(frameStarts(0, false, false)).toBe(false);
    expect(frameStarts(0, true, true)).toBe(false);
    expect(frameStarts(1, true, false)).toBe(false);
    expect(frameStarts(2, true, false)).toBe(false);
  });
});

describe("nudge keys", () => {
  const items: SheetItem[] = [
    item({ kind: "symbol", device: "K1", key: "control:K1" }),
    item({ kind: "symbol", device: "K1/table", key: "control:K1/table" }),
    item({ kind: "symbol", device: "M1", key: "power:M1" }),
    item({ kind: "label", key: "text:3" }),
    item({ kind: "wire", key: "K1:A2>M1:1" }),
  ];

  it("moves the symbols of a selected device, not its contact table", () => {
    expect(nudgeKeys(items, { kind: "device", id: "K1" }, null)).toEqual(["control:K1"]);
  });

  it("moves the symbols of every device of a group; wires are not nudged", () => {
    expect(nudgeKeys(items, null, { devices: ["K1", "M1"], wires: ["K1:A2>M1:1"] })).toEqual([
      "control:K1",
      "power:M1",
    ]);
  });

  it("moves a selected free text by its own key, and nothing without a selection", () => {
    expect(nudgeKeys(items, { kind: "text", id: 3 }, null)).toEqual(["text:3"]);
    expect(nudgeKeys(items, null, null)).toEqual([]);
  });
});

describe("delete targets", () => {
  it("lists a group's wires before its devices", () => {
    expect(deleteTargets(null, { devices: ["K1"], wires: ["W"] })).toEqual([
      { kind: "wire", key: "W" },
      { kind: "device", id: "K1" },
    ]);
  });

  it("deletes the single selection, and nothing when there is none", () => {
    expect(deleteTargets({ kind: "device", id: "K1" }, null)).toEqual([{ kind: "device", id: "K1" }]);
    expect(deleteTargets(null, null)).toEqual([]);
  });
});

describe("group membership", () => {
  it("takes a symbol by its device and a wire by its key", () => {
    const group = { devices: ["K1"], wires: ["W"] };
    expect(itemInGroup(item({ device: "K1" }), group)).toBe(true);
    expect(itemInGroup(item({ kind: "wire", key: "W" }), group)).toBe(true);
    expect(itemInGroup(item({ device: "M1" }), group)).toBe(false);
  });
});

describe("mock frame and nudge", () => {
  it("takes the devices and wires lying fully inside the frame", () => {
    const whole = mockPanelGroup(2, 0, 0, 1680, 1184);
    expect(whole.devices).toContain("SB1");
    expect(whole.wires).toContain("SB1:2>K1:A2");
    expect(mockPanelGroup(2, 0, 0, 1, 1)).toEqual({ devices: [], wires: [] });
  });

  it("shifts every key of a move_many by the same page units", () => {
    const before = mockPanelSheet(2).items.find((i) => i.device === "SB1")!.bbox[0];
    mockPanelLayoutEdit({ kind: "move_many", keys: ["control:SB1"], dx: 20, dy: 0 });
    const after = mockPanelSheet(2).items.find((i) => i.device === "SB1")!.bbox[0];
    expect(after - before).toBe(20);
  });
});
