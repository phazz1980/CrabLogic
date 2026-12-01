// Coordinates and command arguments of the panel sheets. Page units are quarter millimetres
// (as the drawing ops); the commands take millimetres. Kept free of React for the tests.

import type { PanelHit, PanelLayoutEdit } from "../api";

/** Drag type of a palette row: its value is the palette id of the element. */
export const PALETTE_DRAG_TYPE = "application/crablogic-panel";

/** Page units (quarter millimetres) per millimetre. */
export const UNITS_PER_MM = 4;

export interface Point {
  x: number;
  y: number;
}

/** Page units to millimetres, rounded to hundredths. */
export function toMm(units: number): number {
  return Math.round((units / UNITS_PER_MM) * 100) / 100;
}

/** Millimetres to page units. */
export function toUnits(mm: number): number {
  return mm * UNITS_PER_MM;
}

/** Tolerance of a hit in page units: screen pixels at the current zoom. */
export function hitTolerance(pixels: number, screenPerUnit: number): number {
  return screenPerUnit > 0 ? pixels / screenPerUnit : pixels;
}

/** Displacement between two points of the sheet, in millimetres. */
export function deltaMm(from: Point, to: Point): { dx: number; dy: number } {
  return { dx: toMm(to.x - from.x), dy: toMm(to.y - from.y) };
}

/** The move of a symbol or label for a drag from `from` to `to`; null when nothing moved.
 * `panel_layout_edit` takes page units (a quarter of a millimetre), like the layout stores them. */
export function moveEdit(key: string, from: Point, to: Point): PanelLayoutEdit | null {
  const dx = Math.round(to.x - from.x);
  const dy = Math.round(to.y - from.y);
  if (dx === 0 && dy === 0) return null;
  return { kind: "move", key, dx, dy };
}

/** Terminal reference of the commands: `K1:A1`. */
export function portRef(device: string, port: string): string {
  return `${device}:${port}`;
}

/** Arguments of `link_panel_terminals`, or null when the drag ends on its own terminal. */
export function linkArgs(
  from: { device: string; port: string },
  to: { device: string; port: string },
): { from: string; to: string } | null {
  if (from.device === to.device && from.port === to.port) return null;
  return { from: portRef(from.device, from.port), to: portRef(to.device, to.port) };
}

/** Whether a release point stands on the terminal the drag started from: nothing is connected then. */
export function onTerminal(start: Point, cur: Point, tol: number): boolean {
  return Math.hypot(cur.x - start.x, cur.y - start.y) <= tol;
}

/** Key of the supply line a probe found under the pointer, or null. */
export function busKey(hit: PanelHit | null | undefined): string | null {
  return hit?.what === "bus" ? hit.key : null;
}

/** Whether a hit starts a drag that changes the layout or a text. */
export function isDragHit(hit: PanelHit): boolean {
  return (
    hit.what === "symbol" ||
    hit.what === "label" ||
    hit.what === "bend" ||
    hit.what === "jog_level" ||
    hit.what === "jog" ||
    hit.what === "text" ||
    hit.what === "bus"
  );
}

/**
 * Whether a press starts the group frame: the left button over nothing on the sheet (not blocked by
 * Shift over an element). The middle button pans; a press over an element keeps its own drag.
 */
export function frameStarts(button: number, overNothing: boolean, blocked: boolean): boolean {
  return button === 0 && overNothing && !blocked;
}
