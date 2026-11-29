import { describe, expect, it } from "vitest";
import { durationMs, durationParts, durationText, joinParts } from "./duration";

describe("duration", () => {
  it("reads every unit of the backend", () => {
    expect(durationMs("5s")).toBe(5000);
    expect(durationMs(" 250 ms ")).toBe(250);
    expect(durationMs("1.5s")).toBe(1500);
    expect(durationMs("2m")).toBe(120_000);
    expect(durationMs("1h")).toBe(3_600_000);
    expect(durationMs("5")).toBeNull();
  });

  it("writes the largest whole unit", () => {
    expect(durationText(120_000)).toBe("2m");
    expect(durationText(90_000)).toBe("90s");
    expect(durationText(1500)).toBe("1500ms");
    expect(durationText(0)).toBe("0ms");
  });

  it("splits into minutes, seconds and milliseconds and joins back", () => {
    expect(durationParts(3_725_250)).toEqual({ min: 62, sec: 5, ms: 250 });
    expect(joinParts("1", "30", "")).toBe(90_000);
    expect(joinParts("", "", "250")).toBe(250);
    expect(joinParts("1", "-2", "0")).toBeNull();
    expect(joinParts("a", "0", "0")).toBeNull();
  });
});
