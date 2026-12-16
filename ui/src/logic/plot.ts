export type Sample = [number, number];

/** Coordinates in a 1000 by 100 view box. Keep the sample before the visible interval. */
export function plotLine(points: Sample[], digital: boolean, now: number, seconds: number) {
  let lo = digital ? 0 : Infinity;
  let hi = digital ? 1 : -Infinity;
  for (const [, value] of points) {
    lo = Math.min(lo, value);
    hi = Math.max(hi, value);
  }
  if (!points.length) return { path: "", lo: 0, hi: 1 };
  const x = (t: number) => ((t - now + seconds) * 1000 / seconds).toFixed(2);
  const y = (v: number) => hi === lo ? "50" : (90 - 80 * (v - lo) / (hi - lo)).toFixed(2);
  const parts = points.map(([t, v], i) =>
    i && digital ? `H${x(t)}V${y(v)}` : `${i ? "L" : "M"}${x(t)} ${y(v)}`,
  );
  return { path: parts.join("") + (digital ? "H1000" : ""), lo, hi };
}

export function sampleAt(points: Sample[], t: number) {
  let low = 0, high = points.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (points[mid][0] <= t) low = mid + 1;
    else high = mid;
  }
  return points[low - 1]?.[1];
}
