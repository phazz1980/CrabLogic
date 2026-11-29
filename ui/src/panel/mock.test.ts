import { describe, expect, it } from "vitest";
import { mockPanelSheet, mockPanelSheets, opsBox } from "@/panel/mock";

describe("mock panel", () => {
  it("is an A3 document with three sheets and one error", () => {
    const info = mockPanelSheets();
    expect(info.format).toBe("A3");
    expect(info.lang).toBe("ru");
    expect(info.page).toEqual({ w: 1680, h: 1184 });
    expect(info.sheets.map((s) => s.title)).toEqual(["Титульный лист", "Силовая схема", "Схема управления"]);
    expect(info.sheets.map((s) => s.kind)).toEqual(["title", "power", "control"]);
    expect(info.errors).toBe(1);
  });

  it("loads each sheet with a frame and items whose op indices are in range", () => {
    for (const s of mockPanelSheets().sheets) {
      const sheet = mockPanelSheet(s.index);
      expect(sheet.index).toBe(s.index);
      expect(sheet.frame.length).toBeGreaterThan(0);
      for (const item of sheet.items) {
        expect(item.ops.length).toBeGreaterThan(0);
        for (const i of item.ops) expect(i).toBeGreaterThanOrEqual(0);
        for (const i of item.ops) expect(i).toBeLessThan(sheet.ops.length);
      }
    }
  });

  it("shows the breaker, contactor and motor symbols on the power sheet", () => {
    const devices = mockPanelSheet(1).items.filter((i) => i.kind === "symbol").map((i) => i.device);
    expect(devices).toEqual(["QF1", "K1", "M1"]);
    const wires = mockPanelSheet(1).items.filter((i) => i.kind === "wire");
    expect(wires.map((w) => w.key)).toContain("K1:2>M1:L1");
  });

  it("gives an item a bbox that covers its ops", () => {
    const sheet = mockPanelSheet(1);
    for (const item of sheet.items) {
      const [x, y, w, h] = item.bbox;
      const [ox, oy, ow, oh] = opsBox(item.ops.map((i) => sheet.ops[i]));
      expect(x).toBeCloseTo(ox);
      expect(y).toBeCloseTo(oy);
      expect(w).toBeCloseTo(ow);
      expect(h).toBeCloseTo(oh);
    }
  });

  it("rejects an unknown sheet with a Russian message", () => {
    expect(() => mockPanelSheet(9)).toThrow("Нет листа 9");
  });
});
