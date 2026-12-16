import type { SimPort } from "@crab/shared/api";

export const MIN_PULSE_GAP_MS = 185;
const WIRE_SPEED = 0.65 / 2; // Sheet pixels per millisecond.
const MAX_TRAVEL_MS = 2300;

export function pulseDue(previous: SimPort | undefined, next: SimPort | undefined, sincePulse: number): boolean {
  if (!previous || !next || sincePulse < MIN_PULSE_GAP_MS) return false;
  return !Object.is(previous.value, next.value) ||
    (typeof next.value === "boolean" && next.hz != null && Number.isFinite(next.hz) && next.hz > 0 &&
      sincePulse >= 1000 / next.hz);
}

type Point = [number, number];
type Segment = { a: Point; b: Point; at: number };
const distance = (a: Point, b: Point) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]);

/** Routes are emitted trunk-first; later routes start somewhere on the network laid so far. */
export function wireRouteTiming(branches: readonly { to: string; points: readonly Point[] }[]) {
  const segments: Segment[] = [];
  const offsets = new Map<string, number>();
  let longest = 0;
  for (const { to, points } of branches) {
    const start = points[0];
    let offset = 0;
    if (start && segments.length) {
      const parent = segments.find(({ a, b }) =>
        distance(a, start) + distance(start, b) === distance(a, b),
      );
      if (parent) offset = parent.at + distance(parent.a, start);
    }
    offsets.set(to, offset);
    let at = offset;
    for (let i = 1; i < points.length; i++) {
      const [a, b] = [points[i - 1], points[i]];
      if (distance(a, b) === 0) continue;
      segments.push({ a, b, at });
      at += distance(a, b);
    }
    longest = Math.max(longest, at);
  }
  return { offsets, speed: Math.max(WIRE_SPEED, longest / MAX_TRAVEL_MS) };
}

export function wirePulseTiming(length: number, offset = 0, speed = WIRE_SPEED) {
  return {
    delay: Math.round(offset / speed),
    duration: Math.round(Math.max(180, Math.min(MAX_TRAVEL_MS, length / speed))),
  };
}
