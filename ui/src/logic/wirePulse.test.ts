import { describe, expect, it } from "vitest";
import { MIN_PULSE_GAP_MS, pulseDue, wirePulseTiming, wireRouteTiming } from "./wirePulse";

describe("wire pulses", () => {
  it("lights only after a change, not when first read, steady, or disconnected", () => {
    const lo = { value: false };
    const hi = { value: true };
    expect(pulseDue(undefined, lo, Infinity)).toBe(false);
    expect(pulseDue(hi, hi, Infinity)).toBe(false);
    expect(pulseDue(lo, hi, Infinity)).toBe(true);
    expect(pulseDue(hi, lo, Infinity)).toBe(true);
    expect(pulseDue(hi, undefined, Infinity)).toBe(false);
    expect(pulseDue({ value: "old" }, { value: "new" }, Infinity)).toBe(true);
  });

  it("limits rapid changes and uses an available measured frequency for cadence", () => {
    expect(pulseDue({ value: false }, { value: true }, 99)).toBe(false);
    expect(pulseDue({ value: false }, { value: true }, 100)).toBe(true);
    expect(pulseDue({ value: 1 }, { value: 2 }, MIN_PULSE_GAP_MS - 1)).toBe(false);
    expect(pulseDue({ value: true }, { value: true, hz: 2 }, 499)).toBe(false);
    expect(pulseDue({ value: true }, { value: true, hz: 2 }, 500)).toBe(true);
  });

  it("passes the pulse along branches in travel order at a shared speed", () => {
    const t = wireRouteTiming([
      { to: "first", points: [[0, 0], [200, 0], [200, 100]] },
      { to: "second", points: [[100, 0], [100, 100]] },
      { to: "third", points: [[100, 50], [160, 50]] },
    ]);
    expect([...t.offsets.values()]).toEqual([0, 100, 150]);
    expect(wirePulseTiming(100, 0, t.speed).duration).toEqual(wirePulseTiming(100, 100, t.speed).delay);
    expect(wirePulseTiming(100, 150, t.speed).delay).toBeGreaterThan(wirePulseTiming(100, 100, t.speed).delay);
  });
});
