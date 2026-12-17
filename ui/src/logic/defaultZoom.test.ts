import { describe, expect, it, vi, afterEach } from "vitest";
import {
  DEFAULT_LOGIC_ZOOM,
  loadLogicZoom,
  logicZoomFactor,
  logicZoomLabel,
  parseLogicZoom,
  saveLogicZoom,
  sheetBlocksCenter,
} from "./defaultZoom";

afterEach(() => {
  vi.unstubAllGlobals();
});

function installStorage(initial: Record<string, string> = {}) {
  const store = new Map(Object.entries(initial));
  vi.stubGlobal("window", {
    localStorage: {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => {
        store.set(k, v);
      },
    },
  });
  return store;
}

describe("logic canvas default zoom", () => {
  it("defaults to 100% when storage is empty or unavailable", () => {
    expect(DEFAULT_LOGIC_ZOOM).toBe(100);
    installStorage();
    expect(loadLogicZoom()).toBe(100);
    vi.unstubAllGlobals();
    expect(loadLogicZoom()).toBe(100);
  });

  it("saves and reloads valid choices and falls back on invalid values", () => {
    const store = installStorage();
    saveLogicZoom(150);
    expect(loadLogicZoom()).toBe(150);
    saveLogicZoom("fit");
    expect(loadLogicZoom()).toBe("fit");

    store.set("crablogic.logicZoom", "999");
    expect(loadLogicZoom()).toBe(100);
    store.set("crablogic.logicZoom", "not-json");
    expect(loadLogicZoom()).toBe(100);
  });

  it("parses select values and computes zoom factors and labels", () => {
    expect(parseLogicZoom("fit")).toBe("fit");
    expect(parseLogicZoom("75")).toBe(75);
    expect(parseLogicZoom("100")).toBe(100);
    expect(parseLogicZoom("42")).toBe(100);

    expect(logicZoomFactor(100)).toBe(1);
    expect(logicZoomFactor(150)).toBe(1.5);
    expect(logicZoomFactor("fit")).toBeNull();

    expect(logicZoomLabel(100)).toBe("100%");
    expect(logicZoomLabel("fit")).toBe("по размеру схемы");
  });

  it("computes the bounding-box center only for blocks on the target sheet", () => {
    expect(sheetBlocksCenter([], 1)).toBeNull();
    const blocks = [
      { sheet: 1, x: 100, y: 200, w: 80, h: 40 },
      { sheet: 1, x: 300, y: 260, w: 100, h: 60 },
      { sheet: 2, x: 5000, y: 5000, w: 200, h: 200 },
    ];
    expect(sheetBlocksCenter(blocks, 1)).toEqual({ x: 250, y: 260 });
    expect(sheetBlocksCenter(blocks, 3)).toBeNull();
  });
});
