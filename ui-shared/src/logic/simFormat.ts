// Pure helpers of the simulation view: how values are shown, how typed values are kept
// within the bounds of a port, and which ports belong to a block.

import type { SimPort } from "../api";

/** Longest shown text value; a longer one is cut and ends with an ellipsis. */
export const SIM_TEXT_MAX = 16;
/** Step of «Шаг», in milliseconds. */
export const SIM_STEP_DEFAULT_MS = 100;
export const SIM_STEP_MIN_MS = 1;
export const SIM_STEP_MAX_MS = 60_000;

/** Text of a value on the canvas: bool as 1/0, numbers up to 3 decimals, text cut to 16 characters. */
export function formatSimValue(value: boolean | number | string): string {
  if (typeof value === "boolean") return value ? "1" : "0";
  if (typeof value === "number") return formatNumber(value);
  const chars = [...value];
  if (chars.length <= SIM_TEXT_MAX) return value;
  return `${chars.slice(0, SIM_TEXT_MAX).join("")}…`;
}

/**
 * Text of an output label: a fast-flipping bool shows «≈» instead of the 0/1 that would strobe
 * at the frame rate; every other port shows its value as usual.
 */
export function formatSimLabel(port: SimPort): string {
  if (port.hz !== undefined) return simHzTitle(port.hz);
  if (port.changing) return "≈";
  return formatSimValue(port.value);
}

/** Frequency shown on a fast signal. */
export function simHzTitle(hz: number): string {
  return `≈${hz} Гц`;
}

function formatNumber(value: number): string {
  if (!Number.isFinite(value)) return String(value);
  if (Number.isInteger(value)) return String(value);
  // Three decimals, then the trailing zeros go; "-0" is shown as "0".
  const text = value.toFixed(3).replace(/\.?0+$/, "");
  return text === "-0" ? "0" : text;
}

/** Bounds of a numeric port, as the simulation frame gives them. */
export interface SimBounds {
  min?: number;
  max?: number;
  int?: boolean;
}

/** A typed number kept within the port: rounded when the port is whole, clamped to min and max. */
export function normalizeSimNumber(value: number, bounds: SimBounds): number {
  let v = bounds.int ? Math.round(value) : value;
  if (bounds.min !== undefined && v < bounds.min) v = bounds.min;
  if (bounds.max !== undefined && v > bounds.max) v = bounds.max;
  return v;
}

/** The step of «Шаг» in milliseconds: a whole number from 1 to 60000; a bad value gives the default. */
export function normalizeStepMs(raw: number): number {
  if (!Number.isFinite(raw)) return SIM_STEP_DEFAULT_MS;
  return Math.min(SIM_STEP_MAX_MS, Math.max(SIM_STEP_MIN_MS, Math.round(raw)));
}

/** The ports of one block, keyed by port name (the frame keys them `block.port`). */
export function simPortsOfBlock(
  ports: Record<string, SimPort>,
  blockId: string,
): Record<string, SimPort> {
  const out: Record<string, SimPort> = {};
  for (const [key, port] of Object.entries(ports)) {
    const dot = key.indexOf(".");
    if (dot < 0 || key.slice(0, dot) !== blockId) continue;
    out[key.slice(dot + 1)] = port;
  }
  return out;
}

/** The ports of a frame grouped by block in one pass: `block → port → value`. */
export function groupSimPorts(
  ports: Record<string, SimPort>,
): Map<string, Record<string, SimPort>> {
  const byBlock = new Map<string, Record<string, SimPort>>();
  for (const [key, port] of Object.entries(ports)) {
    const dot = key.indexOf(".");
    if (dot < 0) continue;
    const block = key.slice(0, dot);
    let entry = byBlock.get(block);
    if (!entry) {
      entry = {};
      byBlock.set(block, entry);
    }
    entry[key.slice(dot + 1)] = port;
  }
  return byBlock;
}

/** Same value and the same way of setting it: the label of the port need not be drawn again. */
export function sameSimPort(a: SimPort | undefined, b: SimPort | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.value === b.value &&
    a.edit === b.edit &&
    a.forced === b.forced &&
    a.hint === b.hint &&
    a.hz === b.hz &&
    a.changing === b.changing &&
    a.min === b.min &&
    a.max === b.max &&
    a.int === b.int
  );
}

/** Same ports of a block between two frames (both missing counts as the same). */
export function sameSimPorts(
  a: Record<string, SimPort> | undefined,
  b: Record<string, SimPort> | undefined,
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  return keys.every((k) => sameSimPort(a[k], b[k]));
}

/**
 * Look of a link when the simulation runs: a true bool link is thick and full, a false one
 * thin and faded; any other link keeps the normal width. A fast-flipping bool (`hz`) keeps a
 * steady middle width and full opacity and moves as a dashed line instead (`flow`), so the
 * link does not strobe with the frames.
 */
export function simEdgeLook(source: SimPort | undefined): {
  width: number;
  opacity: number;
  flow: boolean;
} {
  if (source && typeof source.value === "boolean") {
    if (source.changing || source.hz !== undefined) return { width: 2, opacity: 1, flow: true };
    return source.value
      ? { width: 3, opacity: 1, flow: false }
      : { width: 1.5, opacity: 0.7, flow: false };
  }
  return { width: 1.5, opacity: 1, flow: false };
}
