import { describe, expect, it } from "vitest";
import { busKey, onTerminal, portRef } from "@/panel/geometry";

describe("connect from a terminal", () => {
  it("builds the terminal reference as the commands take it", () => {
    expect(portRef("K1", "A1")).toBe("K1:A1");
  });

  it("treats a release within the tolerance of the start terminal as no connection", () => {
    expect(onTerminal({ x: 100, y: 50 }, { x: 102, y: 51 }, 4)).toBe(true);
    expect(onTerminal({ x: 100, y: 50 }, { x: 120, y: 50 }, 4)).toBe(false);
  });

  it("takes the supply line under the pointer from the probe, and nothing else", () => {
    expect(busKey({ what: "bus", index: 1, k: 0, key: "bus:1:0" })).toBe("bus:1:0");
    expect(busKey({ what: "port", device: "K1", port: "A1", x: 0, y: 0 })).toBeNull();
    expect(busKey(null)).toBeNull();
    expect(busKey(undefined)).toBeNull();
  });
});
