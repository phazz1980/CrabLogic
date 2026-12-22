import { describe, expect, it } from "vitest";
import type { DebugFrame } from "@crab/shared/api";
import { DebugPlayback } from "./debugPlayback";
import { debugToSimFrame } from "@crab/shared/debugFrame";
import { formatSimLabel } from "@crab/shared/logic/simFormat";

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
  it("enters at 10 Hz, stays active at 7 Hz and leaves at 5 Hz", () => {
    const pb = new DebugPlayback();
    pb.push(makeFrame({
      ports: { q: { value: false, forced: false } },
      timeline: { now_ms: 1000, delay_ms: 1000, samples: {
        q: [0, 75, 150, 225, 275, 325, 400, 475, 575, 675].map((t, i) => ({ t, v: i % 2 === 1 })),
      } },
    }), 1000);
    expect(pb.frameAt(1225)!.ports.q.hz).toBeUndefined();
    expect(pb.frameAt(1325)!.ports.q.hz).toBe(10);
    expect(pb.frameAt(1475)!.ports.q.hz).toBe(7);
    expect(pb.frameAt(1675)!.ports.q.hz).toBeUndefined();
  });

  it("keeps 250 ms half periods in binary mode", () => {
    const pb = new DebugPlayback();
    pb.push(makeFrame({
      ports: { q: { value: false, forced: false } },
      timeline: { now_ms: 1000, delay_ms: 1000, samples: {
        q: [0, 250, 500, 750, 1000].map((t, i) => ({ t, v: i % 2 === 1 })),
      } },
    }), 1000);
    for (let t = 1500; t < 2350; t += 11) {
      expect(formatSimLabel(debugToSimFrame(pb.frameAt(t)!).ports.q)).toMatch(/^[01]$/);
    }
    expect(formatSimLabel(debugToSimFrame(pb.frameAt(2350)!).ports.q)).toBe("0");
  });

  it("does not skip a pulse when board seconds round just below 100 ms", () => {
    const pb = new DebugPlayback();
    pb.push(makeFrame({
      ports: { q: { value: true, forced: false } },
      timeline: { now_ms: 400, delay_ms: 400, samples: {
        q: [0, 10, 109.999999999, 210, 310].map((t, i) => ({ t, v: i % 2 === 1 })),
      } },
    }), 1000);
    const q = pb.frameAt(1400)!.ports.q;
    expect(q.pulseTimes).toEqual([1010, 1110, 1210, 1310]);
    expect(q.hz).toBeUndefined();
  });

  it("shows activity on GEN for vertical chart segments with identical timestamps", () => {
    const pb = new DebugPlayback();
    const key = "generator_1.out";
    const samples = [{ t: 0, v: false }];
    for (let i = 1; i <= 20; i++) {
      samples.push({ t: i * 10, v: i % 2 === 0 }, { t: i * 10, v: i % 2 === 1 });
    }
    pb.push(makeFrame({
      ports: { [key]: { value: false, forced: false } },
      timeline: { now_ms: 200, delay_ms: 200, samples: { [key]: samples } },
    }), 1000);
    const port = (t: number) => debugToSimFrame(pb.frameAt(t)!).ports[key];
    expect(formatSimLabel(port(1000))).toBe("0");
    expect(formatSimLabel(port(1010))).toBe("1");
    const active = port(1200);
    expect(active.hz).toBe(50);
    expect(formatSimLabel(active)).toBe("≈50 Гц");
    expect(active.pulseTimes).toEqual([1110]);
    expect(formatSimLabel(port(1399))).toBe("≈50 Гц");
    expect(formatSimLabel(port(1400))).toBe("0");
  });

  it("preserves evenly spaced wire pulses across irregular redraws and equal bool snapshots", () => {
    const pb = new DebugPlayback();
    pb.push(makeFrame({
      ports: { q: { value: false, forced: false } },
      timeline: { now_ms: 600, delay_ms: 600, samples: {
        q: Array.from({ length: 61 }, (_, i) => ({ t: i * 10, v: i % 2 === 1 })),
      } },
    }), 1000);
    const times = [1000, 1100, 1380, 1600, 1601].flatMap(t => pb.frameAt(t)!.ports.q.pulseTimes!);
    expect(times).toEqual([1010, 1110, 1210, 1310, 1410, 1510]);
    expect(pb.frameAt(1601)!.ports.q.hz).toBe(50);
    expect(pb.hasPending(1601)).toBe(true);
    expect(pb.frameAt(1689)!.ports.q.hz).toBe(50);
    expect(pb.frameAt(1700)!.ports.q.hz).toBe(50);
    expect(pb.hasPending(1690)).toBe(true);
    expect(pb.frameAt(1799)!.ports.q.changing).toBe(true);
    expect(pb.frameAt(1800)!.ports.q.changing).toBe(false);
    expect(pb.hasPending(1800)).toBe(false);
  });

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
    // At 5 Hz the label stays binary.
    expect(pb.frameAt(1300)?.ports["b.q"].value).toBe(true);
    expect(pb.hasPending(1300)).toBe(false);
    expect(pb.frameAt(1450)?.ports["b.q"].changing).toBe(false);
    expect(pb.hasPending(1450)).toBe(false);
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

  it("never synthesizes intermediate counts when CTUD wraps", () => {
    const pb = new DebugPlayback();
    pb.push(
      makeFrame({
        ports: { "c.n": { value: 0, forced: false, integer: true } },
        timeline: {
          now_ms: 1000,
          delay_ms: 300,
          samples: {
            "c.n": [
              { t: 600, v: 10 },
              { t: 800, v: 0 },
            ],
          },
        },
      }),
      1000,
    );

    expect(pb.frameAt(1000)?.ports["c.n"].value).toBe(10);
    expect(pb.frameAt(1099)?.ports["c.n"].value).toBe(10);
    expect(pb.frameAt(1100)?.ports["c.n"].value).toBe(0);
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
