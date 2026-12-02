import { describe, expect, it } from "vitest";
import { contrast, fromHex, scheme, SEEDS, tone, toHex } from "./material";

describe("material scheme", () => {
  it("keeps text readable on every seed in light and dark mode", () => {
    for (const { name, color } of SEEDS) {
      for (const dark of [false, true]) {
        const s = scheme(color, dark);
        const ctx = `${name}, dark=${dark}`;
        expect(contrast(s.onSurface, s.surface), `onSurface ${ctx}`).toBeGreaterThanOrEqual(4.5);
        expect(contrast(s.onPrimary, s.primary), `onPrimary ${ctx}`).toBeGreaterThanOrEqual(4.5);
        expect(
          contrast(s.onSurface, s.surfaceContainerHigh),
          `container ${ctx}`,
        ).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("maps the tone extremes to black and white", () => {
    for (const { color } of SEEDS) {
      const black = tone(color, 0);
      const white = tone(color, 100);
      expect(Math.max(black.r, black.g, black.b)).toBeLessThanOrEqual(5);
      expect(Math.min(white.r, white.g, white.b)).toBeGreaterThanOrEqual(250);
    }
  });

  it("round-trips hex strings", () => {
    expect(toHex(fromHex("#4169e1"))).toBe("#4169e1");
  });
});
