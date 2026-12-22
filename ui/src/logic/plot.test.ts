import { describe, expect, it } from "vitest";
import { parseBound, plotLine, sampleAt, type Sample } from "./plot";

describe("debug plots", () => {
  it("draws a pulse shorter than the refresh period and selects the last event at a timestamp", () => {
    const points: Sample[] = [[0,0], [1,0], [1,1], [1.01,1], [1.01,0]];
    expect(sampleAt(points, 1)).toBe(1);
    expect(sampleAt(points, 1.01)).toBe(0);
    expect(plotLine(points, true, 2, 2).path).toContain("H500.00V10.00H505.00V10.00H505.00V90.00");
  });
  it("holds a digital level through the visible interval", () => {
    expect(plotLine([[1,1]], true, 10, 5).path).toBe("M-800.00 10.00H1000");
  });
  it("handles constant readings and missing history", () => {
    expect(plotLine([[1,-3],[2,-3]], false, 2, 2).path).toBe("M500.00 50L1000.00 50");
    expect(plotLine([], false, 1, 2).path).toBe("");
    expect(sampleAt([[3,5]], 2)).toBeUndefined();
  });
  it("applies manual Y range for numeric traces and ignores it for digital", () => {
    const r = plotLine([[0, 5], [2, 5]], false, 2, 2, { min: 0, max: 10 });
    expect(r.lo).toBe(0);
    expect(r.hi).toBe(10);
    expect(r.path).toBe("M0.00 50.00L1000.00 50.00");
    const digital = plotLine([[0, 0], [2, 1]], true, 2, 2, { min: -10, max: 10 });
    expect(digital.lo).toBe(0);
    expect(digital.hi).toBe(1);
  });
  it("swaps inverted manual bounds and parses decimal comma", () => {
    const r = plotLine([[0, 5]], false, 2, 2, { min: 10, max: 0 });
    expect(r.lo).toBe(0);
    expect(r.hi).toBe(10);
    expect(parseBound("12,5")).toBe(12.5);
    expect(parseBound("  ")).toBeUndefined();
    expect(parseBound("abc")).toBeUndefined();
  });
});
