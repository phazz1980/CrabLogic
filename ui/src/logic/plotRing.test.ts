import { describe, expect, it } from "vitest";
import { advancePlotTime, PlotHistory, SampleRing } from "./plotRing";

it("scrolls between packets, stops at the last sample and resets across sessions", () => {
  let t = 1;
  for (let i = 0; i < 60; i++) {
    const latest = 1.35 + Math.floor(i / 9) * 0.15;
    const next = advancePlotTime(t, latest, 1 / 60);
    expect(next - t).toBeGreaterThan(0.014);
    expect(next - t).toBeLessThan(0.019);
    t = next;
  }
  expect(advancePlotTime(t, 2.3, 1)).toBe(2.3);
  expect(advancePlotTime(t, 0.2, 1 / 60)).toBe(0);
});

describe("plot history", () => {
  it("wraps in order and keeps snapshots immutable", () => {
    const ring = new SampleRing(3);
    const old = ring.append(
      [
        [0, 1],
        [1, 2],
      ],
      0,
      false,
    );
    expect(
      ring.append(
        [
          [2, 3],
          [3, 4],
        ],
        0,
        false,
      ),
    ).toEqual([
      [1, 2],
      [2, 3],
      [3, 4],
    ]);
    expect(old).toEqual([
      [0, 1],
      [1, 2],
    ]);
    expect(ring.append([], 3, false)).toEqual([
      [2, 3],
      [3, 4],
    ]);
  });

  it("keeps transitions at the same timestamp and ignores flat digital tails", () => {
    const ring = new SampleRing();
    expect(
      ring.append(
        [
          [0, 0],
          [1, 0],
          [1, 1],
          [1, 0],
          [2, 0],
        ],
        0,
        true,
      ),
    ).toEqual([
      [0, 0],
      [1, 1],
      [1, 0],
    ]);
  });

  it("handles cursor resets, session changes and removed signals", () => {
    const history = new PlotHistory();
    function feed(session: number, cursor: number, reset = false) {
      return history.merge(
        {
          session,
          now: 5,
          online: true,
          traces: [{ name: "x", digital: false, points: [[cursor, cursor]], cursor, reset }],
        },
        10,
      ).traces[0].points;
    }
    feed(1, 1);
    expect(history.request(10)).toEqual({ session: 1, cursors: { x: 1 }, seconds: 10 });
    expect(feed(1, 2)).toEqual([
      [1, 1],
      [2, 2],
    ]);
    expect(feed(1, 3, true)).toEqual([[3, 3]]);
    expect(feed(2, 1)).toEqual([[1, 1]]);
    history.merge({ session: 2, online: true, now: 6, traces: [] }, 10);
    expect(history.request(10).cursors).toEqual({});
    expect(feed(2, 2)).toEqual([[2, 2]]);
  });
});
