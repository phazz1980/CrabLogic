import { describe, expect, it } from "vitest";
import { handlePort, inHandle, linkColor, outHandle, portY, signalColor, snapToGrid } from "./ports";

describe("port position", () => {
  it("puts the first port of a box in the first row, below the 20-unit header", () => {
    expect(portY("box", 0, 1, 70)).toBe(30);
  });

  it("puts port i of a box at 20 + 20 * (i + 0.5)", () => {
    expect(portY("box", 2, 3, 100)).toBe(70);
  });

  it("centres a single port of a get/set tag and shares the side between two ports", () => {
    expect(portY("set", 0, 1, 20)).toBe(10);
    expect(portY("get", 0, 1, 20)).toBe(10);
    expect(portY("set", 0, 2, 40)).toBe(10);
    expect(portY("set", 1, 2, 40)).toBe(30);
  });
});

describe("handles and colours", () => {
  it("round-trips the port name of an input or output handle", () => {
    expect(handlePort(inHandle("a"), "in")).toBe("a");
    expect(handlePort(outHandle("out"), "out")).toBe("out");
    expect(handlePort(outHandle("out"), "in")).toBeNull();
    expect(handlePort(null, "in")).toBeNull();
  });

  it("colours bool, int, float and string with the signal variables, generic types with the text colour", () => {
    expect(signalColor("bool")).toBe("var(--signal-bool)");
    expect(signalColor("float")).toBe("var(--signal-float)");
    expect(signalColor("any")).toBeUndefined();
    expect(linkColor("any")).toBe("var(--md-outline)");
  });

  it("snaps to the grid of 10", () => {
    expect(snapToGrid(14)).toBe(10);
    expect(snapToGrid(16)).toBe(20);
  });
});
