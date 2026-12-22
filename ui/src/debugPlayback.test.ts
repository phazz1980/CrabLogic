import { describe, expect, it } from "vitest";
import type { DebugFrame } from "@crab/shared/api";
import { DebugPlayback } from "./debugPlayback";

function makeFrame(overrides: Partial<DebugFrame> = {}): DebugFrame {
  return {
    connected: true,
    online: true,
    status: "ok",
    needs_password: false,
    stale: false,
    diag: null,
    values: [],
    texts: [],
    forced: 0,
    address: null,
    ports: {},
    ...overrides,
  };
}

describe("DebugPlayback", () => {
  it("plays back rapid boolean edges between polls in order", () => {
    const pb = new DebugPlayback();
    pb.push(
      makeFrame({
        ports: { "b.q": { value: true, forced: false } },
        timeline: {
          now_ms: 1000,
          delay_ms: 350,
          samples: {
            "b.q": [
              { t: 600, v: false },
              { t: 700, v: true },
              { t: 800, v: false },
              { t: 900, v: true },
            ],
          },
        },
      }),
      1000,
    );

    // target = 1000 - 0 - 350 = 650 => still false
    expect(pb.frameAt(1000)?.ports["b.q"].value).toBe(false);
    expect(pb.hasPending(1000)).toBe(true);
    // target = 750 => true
    expect(pb.frameAt(1100)?.ports["b.q"].value).toBe(true);
    // target = 850 => false
    expect(pb.frameAt(1200)?.ports["b.q"].value).toBe(false);
    // target = 950 => true, nothing pending after
    expect(pb.frameAt(1300)?.ports["b.q"].value).toBe(true);
    expect(pb.hasPending(1300)).toBe(false);
  });

  it("interpolates float values smoothly between samples", () => {
    const pb = new DebugPlayback();
    pb.push(
      makeFrame({
        ports: { "s.v": { value: 10.5, forced: false } },
        timeline: {
          now_ms: 1000,
          delay_ms: 300,
          samples: {
            "s.v": [
              { t: 600, v: 0.5 },
              { t: 800, v: 10.5 },
            ],
          },
        },
      }),
      1000,
    );

    // target = 700 => halfway between 0.5 and 10.5
    expect(pb.frameAt(1000)?.ports["s.v"].value).toBeCloseTo(5.5, 5);
  });

  it("rounds interpolated integer samples", () => {
    const pb = new DebugPlayback();
    pb.push(
      makeFrame({
        ports: { "c.n": { value: 10, forced: false } },
        timeline: {
          now_ms: 1000,
          delay_ms: 300,
          samples: {
            "c.n": [
              { t: 600, v: 0 },
              { t: 800, v: 10 },
            ],
          },
        },
      }),
      1000,
    );

    // target = 700 => 5; target = 750 => 7.5 -> 8
    expect(pb.frameAt(1000)?.ports["c.n"].value).toBe(5);
    expect(pb.frameAt(1050)?.ports["c.n"].value).toBe(8);
  });

  it("shows forced ports immediately without buffering delay", () => {
    const pb = new DebugPlayback();
    pb.push(
      makeFrame({
        ports: { "b.q": { value: false, forced: false } },
        timeline: {
          now_ms: 1000,
          delay_ms: 350,
          samples: {
            "b.q": [
              { t: 600, v: true },
              { t: 900, v: false },
            ],
          },
        },
      }),
      1000,
    );

    // Force to true; must show immediately.
    pb.push(
      makeFrame({
        forced: 1,
        ports: { "b.q": { value: true, forced: true } },
      }),
      1050,
    );
    expect(pb.frameAt(1050)?.ports["b.q"].value).toBe(true);
    expect(pb.hasPending(1050)).toBe(false);
  });

  it("resets on disconnect or offline frame", () => {
    const pb = new DebugPlayback();
    pb.push(
      makeFrame({
        ports: { "b.q": { value: true, forced: false } },
        timeline: {
          now_ms: 1000,
          delay_ms: 350,
          samples: { "b.q": [{ t: 900, v: true }] },
        },
      }),
      1000,
    );
    expect(pb.hasPending(1000)).toBe(true);

    pb.push(makeFrame({ connected: false, online: false, ports: {} }), 1100);
    expect(pb.hasPending(1100)).toBe(false);
    expect(pb.frameAt(1100)?.connected).toBe(false);
  });
});
