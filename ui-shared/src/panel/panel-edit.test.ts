import { beforeEach, describe, expect, it } from "vitest";
import {
  mockPanelDelete,
  mockPanelDeviceList,
  mockPanelDrop,
  mockPanelLayoutEdit,
  mockPanelPalette,
  mockPanelRun,
  mockPanelSheet,
  resetPanelMock,
} from "./mock";
import { deltaMm, linkArgs, moveEdit, toMm, toUnits, hitTolerance } from "./geometry";
import { selectionOfHit } from "./selection";
import { supplyActions } from "./supplyEdit";

beforeEach(() => resetPanelMock());

describe("coordinates", () => {
  it("converts page units (quarter millimetres) to millimetres and back", () => {
    expect(toMm(400)).toBe(100);
    expect(toUnits(25)).toBe(100);
    expect(toMm(toUnits(12.5))).toBe(12.5);
  });

  it("gives a hit tolerance in page units at the zoom", () => {
    expect(hitTolerance(6, 2)).toBe(3);
    expect(hitTolerance(6, 0)).toBe(6);
  });

  it("gives the displacement of a drag in millimetres", () => {
    expect(deltaMm({ x: 100, y: 100 }, { x: 140, y: 60 })).toEqual({ dx: 10, dy: -10 });
  });
});

describe("drag commands", () => {
  it("makes one move with the summed delta of the whole drag", () => {
    // The pointer went through several positions; only the release sends a command.
    const path = [
      { x: 100, y: 100 },
      { x: 110, y: 104 },
      { x: 120, y: 96 },
      { x: 140, y: 60 },
    ];
    const edits = [moveEdit("power:K1", path[0], path[path.length - 1])];
    // Page units, as panel_layout_edit takes them.
    expect(edits).toEqual([{ kind: "move", key: "power:K1", dx: 40, dy: -40 }]);
  });

  it("sends no move for a drag that ends where it started", () => {
    expect(moveEdit("power:K1", { x: 8, y: 8 }, { x: 8, y: 8 })).toBeNull();
  });

  it("links two terminals with D:P strings", () => {
    expect(
      linkArgs({ device: "K1", port: "A1" }, { device: "M1", port: "L1" }),
    ).toEqual({ from: "K1:A1", to: "M1:L1" });
  });

  it("links nothing when the drag ends on its own terminal", () => {
    expect(linkArgs({ device: "K1", port: "A1" }, { device: "K1", port: "A1" })).toBeNull();
  });

  it("maps a port hit to its device for the selection", () => {
    expect(selectionOfHit({ what: "port", device: "K1", port: "A1", x: 0, y: 0 })).toEqual({
      kind: "device",
      id: "K1",
    });
  });
});

describe("supply lines", () => {
  it("offers the carry-on entries for a supply line and its end", () => {
    const bus = supplyActions({ what: "bus", index: 1, k: 0, key: "bus:1:0" });
    expect(bus.map((a) => a.label)).toEqual([
      "Продлить линию питания до листа…",
      "Все линии этого листа…",
      "Убрать перенос",
      "Убрать перенос всех линий листа",
      "Перенос автоматически",
    ]);
    expect(supplyActions({ what: "bus_end", index: 1, k: 0, to: 3 }).map((a) => a.label)).toEqual(bus.map((a) => a.label));
  });

  it("builds the bus_to payloads: one line, all lines, automatic", () => {
    const [one, all, off, offAll, auto] = supplyActions({ what: "bus", index: 1, k: 0, key: "bus:1:0" });
    expect(one.edit(4)).toEqual({ kind: "bus_to", index: 1, k: 0, to: 4 });
    expect(all.edit(4)).toEqual({ kind: "bus_to", index: 1, k: null, to: 4 });
    expect(off.edit(null)).toEqual({ kind: "bus_to", index: 1, k: 0, to: 0 });
    expect(offAll.edit(null)).toEqual({ kind: "bus_to", index: 1, k: null, to: 0 });
    expect(auto.edit(null)).toEqual({ kind: "bus_to", index: 1, k: 0, to: null });
  });

  it("builds the line_to payloads for a supply line row", () => {
    const [ask, off, auto] = supplyActions({ what: "line_row", device: "L2.1" });
    expect(ask.ask).toBe(true);
    expect(ask.edit(5)).toEqual({ kind: "line_to", device: "L2.1", to: 5 });
    expect(off.edit(null)).toEqual({ kind: "line_to", device: "L2.1", to: 0 });
    expect(auto.ask).toBe(false);
    expect(auto.edit(null)).toEqual({ kind: "line_to", device: "L2.1", to: null });
  });

  it("offers nothing for other hits", () => {
    expect(supplyActions({ what: "ref", sheet: "power:0" })).toEqual([]);
  });

  it("accepts the new edits in the mock", () => {
    expect(mockPanelLayoutEdit({ kind: "bus_to", index: 1, k: null, to: 3 })).toEqual({ ok: true });
    expect(mockPanelLayoutEdit({ kind: "line_to", device: "L2.1", to: null })).toEqual({ ok: true });
  });
});

describe("mock edits", () => {
  it("lists the palette in three groups", () => {
    const groups = mockPanelPalette();
    expect(groups).toHaveLength(3);
    expect(groups.reduce((n, g) => n + g.items.length, 0)).toBe(8);
  });

  it("drop adds a device to the sheet and to the device list", () => {
    const before = mockPanelSheet(1).items.length;
    const { id } = mockPanelDrop({ palette_id: "breaker/whole", index: 1, x: 900, y: 600 });
    expect(id).toBe("QF2");
    const sheet = mockPanelSheet(1);
    expect(sheet.items.length).toBe(before + 1);
    const added = sheet.items.find((i) => i.device === "QF2");
    expect(added?.kind).toBe("symbol");
    expect(added?.key).toBe("power:QF2");
    expect(mockPanelDeviceList().map((d) => d.id)).toContain("QF2");
  });

  it("refuses a drop on the title sheet", () => {
    expect(() => mockPanelDrop({ palette_id: "breaker/whole", index: 0, x: 10, y: 10 })).toThrow();
  });

  it("moves a symbol by the layout edit in page units", () => {
    const before = mockPanelSheet(1).items.find((i) => i.key === "power:K1");
    mockPanelLayoutEdit({ kind: "move", key: "power:K1", dx: 20, dy: 0 });
    const after = mockPanelSheet(1).items.find((i) => i.key === "power:K1");
    expect(after?.bbox[0]).toBeCloseTo((before?.bbox[0] ?? 0) + 20);
    mockPanelLayoutEdit({ kind: "reset", key: "power:K1" });
    expect(mockPanelSheet(1).items.find((i) => i.key === "power:K1")?.bbox).toEqual(before?.bbox);
  });

  it("links terminals with a wire and deletes it", () => {
    mockPanelRun("link_panel_terminals", { from: "QF1:2", to: "M1:1" });
    const keys = () => mockPanelSheet(1).items.map((i) => i.key);
    expect(keys()).toContain("QF1:2>M1:1");
    mockPanelDelete("QF1:2>M1:1");
    expect(keys()).not.toContain("QF1:2>M1:1");
  });

  it("renames a device and its symbol", () => {
    mockPanelRun("set_panel_device", { id: "M1", new_id: "M2" });
    const sheet = mockPanelSheet(1);
    expect(sheet.items.some((i) => i.device === "M2" && i.key === "power:M2")).toBe(true);
    expect(mockPanelDeviceList().map((d) => d.id)).toContain("M2");
  });

  it("adds a free text that get_panel lists", () => {
    mockPanelRun("set_panel_text", { sheet: "power:0", x_mm: 50, y_mm: 50, text: "Тест" });
    const panel = mockPanelRun("get_panel", {}) as { result: { texts: { text: string }[] } };
    expect(panel.result.texts.map((t) => t.text)).toContain("Тест");
  });

  it("disconnects and reconnects a device via reconnect_panel_device", () => {
    mockPanelRun("reconnect_panel_device", { id: "K1", disconnected: true });
    const afterDisconnect = (
      mockPanelRun("get_panel", {}) as { result: { devices: { id: string; load: string; free?: boolean }[] } }
    ).result.devices;
    expect(afterDisconnect.find((d) => d.id === "K1")?.free).toBe(true);
    expect(afterDisconnect.find((d) => d.id === "QF1")?.load).toBe("");

    mockPanelRun("reconnect_panel_device", { id: "K1", fed_by: "QF1" });
    const afterConnect = (
      mockPanelRun("get_panel", {}) as { result: { devices: { id: string; load: string; free?: boolean }[] } }
    ).result.devices;
    expect(afterConnect.find((d) => d.id === "K1")?.free).toBe(false);
    expect(afterConnect.find((d) => d.id === "QF1")?.load).toBe("K1");
  });
});
