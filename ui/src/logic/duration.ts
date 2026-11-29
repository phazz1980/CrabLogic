// A `duration` parameter is text the backend reads: a number and a unit ("250ms", "5s", "2m",
// "1h"). The properties window edits it as minutes : seconds : milliseconds.

const UNIT_MS = { ms: 1, s: 1000, m: 60_000, h: 3_600_000 } as const;

/** Milliseconds of a duration text; null when the text is not a duration. */
export function durationMs(text: string): number | null {
  const m = /^(\d+(?:\.\d+)?)\s*(ms|s|m|h)$/.exec(text.trim());
  if (!m) return null;
  return Math.round(Number(m[1]) * UNIT_MS[m[2] as keyof typeof UNIT_MS]);
}

/** The text of a duration: in whole minutes, seconds or milliseconds, the largest that fits. */
export function durationText(ms: number): string {
  if (ms > 0 && ms % 60_000 === 0) return `${ms / 60_000}m`;
  if (ms > 0 && ms % 1000 === 0) return `${ms / 1000}s`;
  return `${ms}ms`;
}

/** Minutes, seconds (0–59) and milliseconds (0–999) of a duration. */
export function durationParts(ms: number): { min: number; sec: number; ms: number } {
  return { min: Math.floor(ms / 60_000), sec: Math.floor((ms % 60_000) / 1000), ms: ms % 1000 };
}

/** Joins the three fields (empty — 0); null when one is not a whole non-negative number. */
export function joinParts(min: string, sec: string, ms: string): number | null {
  const parts = [min, sec, ms].map((t) => t.trim() || "0");
  if (!parts.every((t) => /^\d+$/.test(t))) return null;
  const [m, s, x] = parts.map(Number);
  return m * 60_000 + s * 1000 + x;
}
