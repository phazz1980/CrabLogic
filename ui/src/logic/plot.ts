export type Sample = [number, number];

export type YRange = {
  min?: number;
  max?: number;
};

/** Parses a manual axis bound input; blank or invalid strings mean auto-scale. */
export function parseBound(raw: string): number | undefined {
  const trimmed = raw.trim().replace(",", ".");
  if (!trimmed) return undefined;
  const n = Number(trimmed);
  return Number.isFinite(n) ? n : undefined;
}

export function computeRange(points: Sample[], digital: boolean, range?: YRange): { lo: number; hi: number } {
  let lo = digital ? 0 : Infinity;
  let hi = digital ? 1 : -Infinity;
  for (const [, value] of points) {
    lo = Math.min(lo, value);
    hi = Math.max(hi, value);
  }
  if (!points.length) {
    const manualLo = !digital && range?.min != null && Number.isFinite(range.min) ? range.min : 0;
    const manualHi = !digital && range?.max != null && Number.isFinite(range.max) ? range.max : 1;
    return { lo: manualLo, hi: manualHi };
  }
  if (!digital && range) {
    if (range.min != null && Number.isFinite(range.min)) lo = range.min;
    if (range.max != null && Number.isFinite(range.max)) hi = range.max;
    if (lo > hi) {
      const tmp = lo;
      lo = hi;
      hi = tmp;
    }
  }
  return { lo, hi };
}

/** Coordinates in a 1000 by 100 view box. Keep the sample before the visible interval. */
export function plotLine(points: Sample[], digital: boolean, now: number, seconds: number, range?: YRange) {
  const { lo, hi } = computeRange(points, digital, range);
  if (!points.length) return { path: "", lo, hi };
  const x = (t: number) => ((t - now + seconds) * 1000 / seconds).toFixed(2);
  const y = (v: number) => hi === lo ? "50" : (90 - 80 * (v - lo) / (hi - lo)).toFixed(2);
  // On large windows, collapse dense points within the same 1-unit column while preserving
  // high/low transitions (digital) and extrema (numeric) so rendering stays responsive.
  const sampled = points.length > 1500 ? compactPoints(points, digital, now, seconds, 1000) : points;
  const parts = sampled.map(([t, v], i) =>
    i && digital ? `H${x(t)}V${y(v)}` : `${i ? "L" : "M"}${x(t)} ${y(v)}`,
  );
  return { path: parts.join("") + (digital ? "H1000" : ""), lo, hi };
}

/** Collapses dense points within the same pixel column, preserving digital edges and numeric extrema. */
export function compactPoints(
  points: Sample[],
  digital: boolean,
  now: number,
  seconds: number,
  columns: number,
): Sample[] {
  const out: Sample[] = [];
  const start = now - seconds;
  const col = (t: number) => Math.floor(((t - start) * columns) / seconds);
  let i = 0;
  while (i < points.length) {
    const c = col(points[i][0]);
    let j = i + 1;
    while (j < points.length && col(points[j][0]) === c) j++;
    if (j - i <= 2) {
      for (let k = i; k < j; k++) out.push(points[k]);
    } else if (digital) {
      const first = points[i];
      const last = points[j - 1];
      let hasZero = false;
      let hasOne = false;
      for (let k = i; k < j; k++) {
        if (points[k][1] === 0) hasZero = true;
        else hasOne = true;
      }
      out.push(first);
      if (hasZero && hasOne) {
        const opp = first[1] === 0 ? 1 : 0;
        out.push([first[0], opp]);
      }
      out.push(last);
    } else {
      let loIdx = i;
      let hiIdx = i;
      for (let k = i + 1; k < j; k++) {
        if (points[k][1] < points[loIdx][1]) loIdx = k;
        if (points[k][1] > points[hiIdx][1]) hiIdx = k;
      }
      const idxs = [i, Math.min(loIdx, hiIdx), Math.max(loIdx, hiIdx), j - 1];
      for (let m = 0; m < idxs.length; m++) {
        if (m === 0 || idxs[m] !== idxs[m - 1]) out.push(points[idxs[m]]);
      }
    }
    i = j;
  }
  return out;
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
