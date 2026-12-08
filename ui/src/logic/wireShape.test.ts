import { describe, expect, it } from "vitest";
import { wireShape } from "@/logic/wireShape";

describe("wireShape", () => {
  it("forward link with bendY gets its own path with the horizontal segment at bendY", () => {
    const shape = wireShape({ x: 0, y: 0 }, { x: 100, y: 50 }, undefined, -20);
    expect(shape.forward).toBe(true);
    // Stub, vertical at the midpoint (50), horizontal at y -20, vertical at 90 (target stub), into the target.
    expect(shape.path).toBe(
      "M0,0L46,0Q50,0 50,-4L50,-16Q50,-20 54,-20L86,-20Q90,-20 90,-16L90,46Q90,50 94,50L100,50",
    );
    expect(shape.vertical).toEqual({ x: 50, y: -10 });
    expect(shape.horizontal).toEqual({ x: 70, y: -20 });
  });

  it("forward link with bend and bendY uses both values", () => {
    const shape = wireShape({ x: 0, y: 0 }, { x: 100, y: 50 }, 30, 80);
    expect(shape.path).toContain("L30,76Q30,80 34,80");
    expect(shape.vertical).toEqual({ x: 30, y: 40 });
    expect(shape.horizontal).toEqual({ x: 60, y: 80 });
  });

  it("forward link without bendY keeps React Flow's path with centerX", () => {
    const auto = wireShape({ x: 0, y: 0 }, { x: 100, y: 50 }, undefined, undefined);
    expect(auto.path).toBeUndefined();
    expect(auto.centerX).toBeUndefined();
    expect(auto.vertical).toEqual({ x: 50, y: 25 });
    expect(auto.horizontal).toEqual({ x: 70, y: 50 });

    const bent = wireShape({ x: 0, y: 0 }, { x: 100, y: 50 }, 5, undefined);
    // The vertical segment stays between the stubs: 5 is clamped to 10.
    expect(bent.path).toBeUndefined();
    expect(bent.centerX).toBe(10);
  });

  it("backward link passes bendY to React Flow as centerY and has no vertical handle", () => {
    const shape = wireShape({ x: 100, y: 0 }, { x: 0, y: 50 }, undefined, 120);
    expect(shape.forward).toBe(false);
    expect(shape.path).toBeUndefined();
    expect(shape.centerY).toBe(120);
    expect(shape.vertical).toBeNull();
    expect(shape.horizontal).toEqual({ x: 50, y: 120 });
  });

  it("straight forward link at one height gets a detour once bendY is set", () => {
    const shape = wireShape({ x: 0, y: 0 }, { x: 100, y: 0 }, undefined, 40);
    expect(shape.path).toContain("L50,36Q50,40 54,40");
    expect(shape.path).not.toBe(wireShape({ x: 0, y: 0 }, { x: 100, y: 0 }).path);
  });
});
