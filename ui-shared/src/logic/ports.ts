// Geometry and colours of ports, shared by the block node and the edges.

import type { PortTy, ViewShape } from "../api";

/** Grid of the logic sheet, in the units of the layout. */
export const GRID = 10;
/** Height of the block header and of one port row. */
export const HEADER_H = 20;
export const ROW_H = 20;

/**
 * Vertical centre of port `index` of `count` ports, measured from the top of the block.
 * Boxes: header, then one row per port. Variable tags use a second row only for the optional en input.
 */
export function portY(shape: ViewShape, index: number, count: number, h: number): number {
  if (shape === "box") return HEADER_H + ROW_H * (index + 0.5);
  return (h * (index + 0.5)) / Math.max(count, 1);
}

/** Whether the type is generic (matches any signal) rather than a concrete signal type. */
export function isGenericTy(ty: PortTy): boolean {
  return ty === "any" || ty === "number" || ty === "same";
}

/** CSS colour of a signal type; generic types keep the normal text colour (undefined). */
export function signalColor(ty: PortTy): string | undefined {
  switch (ty) {
    case "bool":
      return "var(--signal-bool)";
    case "int":
      return "var(--signal-int)";
    case "float":
      return "var(--signal-float)";
    case "string":
      return "var(--signal-string)";
    default:
      return undefined;
  }
}

/** Stroke colour of a link: the signal colour, or a neutral line for a generic link. */
export function linkColor(ty: PortTy): string {
  return signalColor(ty) ?? "var(--md-outline)";
}

/** MIME type of a block dragged from the library onto the canvas. */
export const LIBRARY_DRAG_TYPE = "application/crablogic-block";

/** Snaps a coordinate to the grid. */
export function snapToGrid(value: number): number {
  return Math.round(value / GRID) * GRID;
}

/** React Flow handle ids: inputs and outputs of one block may share a port name. */
export const inHandle = (port: string): string => `in:${port}`;
export const outHandle = (port: string): string => `out:${port}`;

/** Port name of a handle id (`in:a` -> `a`), or null when the id is not a port handle. */
export function handlePort(handle: string | null | undefined, side: "in" | "out"): string | null {
  if (!handle) return null;
  const prefix = `${side}:`;
  return handle.startsWith(prefix) ? handle.slice(prefix.length) : null;
}
