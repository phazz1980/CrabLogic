export const MIN_COLS = 3;
export const MIN_ROWS = 2;
export const MAX_CELLS = 40;

export type PinSide = "top" | "bottom" | "left" | "right";
export type PinKind = "common" | "power" | "bus";

export interface GridPinForm {
  side: PinSide;
  cell: number;
  kind: PinKind;
  name: string;
  caption: string;
}

export interface SvgPlace {
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
}

export interface ElementFieldInfo {
  name: string;
  caption: string;
}

export interface ElementInfo {
  id: string;
  name: string;
  prefix: string;
  fields: ElementFieldInfo[];
  cols: number;
  rows: number;
  pins: GridPinForm[];
  svg: string;
  svg_at: SvgPlace | null;
  frameless: boolean;
  power_phases?: number | null;
  removable: boolean;
}

export interface ElementFormState {
  id: string | null;
  name: string;
  prefix: string;
  cols: number;
  rows: number;
  pins: GridPinForm[];
  fields: ElementFieldInfo[];
  svg: string;
  svgAt: SvgPlace;
  frameless: boolean;
  powerPhases: number | null;
}

export function placeSvgCentered(cols: number, rows: number): SvgPlace {
  return {
    x: 1,
    y: 1,
    w: Math.max(1, cols - 2),
    h: Math.max(1, rows - 2),
    angle: 0,
  };
}

export function newElementForm(): ElementFormState {
  const cols = 6;
  const rows = 4;
  return {
    id: null,
    name: "",
    prefix: "A",
    cols,
    rows,
    pins: [
      { side: "top", cell: 0, kind: "power", name: "L", caption: "Питание" },
      { side: "top", cell: 1, kind: "power", name: "N", caption: "" },
    ],
    fields: [],
    svg: "",
    svgAt: placeSvgCentered(cols, rows),
    frameless: false,
    powerPhases: null,
  };
}

export function elementFormFromInfo(info: ElementInfo): ElementFormState {
  const cols = clampInt(info.cols || 6, MIN_COLS, MAX_CELLS);
  const rows = clampInt(info.rows || 4, MIN_ROWS, MAX_CELLS);
  return {
    id: info.id,
    name: info.name,
    prefix: info.prefix,
    cols,
    rows,
    pins: info.pins.map((p) => ({
      side: p.side,
      cell: p.cell,
      kind: normalizePinKind(p.kind),
      name: p.name,
      caption: p.caption ?? "",
    })),
    fields: info.fields.map((f) => ({ name: f.name, caption: f.caption ?? "" })),
    svg: info.svg ?? "",
    svgAt: info.svg_at ? { ...info.svg_at } : placeSvgCentered(cols, rows),
    frameless: Boolean(info.frameless),
    powerPhases:
      typeof info.power_phases === "number" && info.power_phases >= 1 && info.power_phases <= 3
        ? info.power_phases
        : null,
  };
}

function normalizePinKind(kind: string): PinKind {
  if (kind === "power" || kind === "bus") return kind;
  return "common";
}

function clampInt(value: number, min: number, max: number): number {
  const n = Math.round(Number.isFinite(value) ? value : min);
  return Math.max(min, Math.min(max, n));
}

export function sideLen(cols: number, rows: number, side: PinSide): number {
  return side === "top" || side === "bottom" ? cols : rows;
}

export function isCellFree(
  pins: GridPinForm[],
  side: PinSide,
  cell: number,
  ignoreIndex?: number,
): boolean {
  return !pins.some((p, i) => i !== ignoreIndex && p.side === side && p.cell === cell);
}

export function nextPinName(pins: GridPinForm[]): string {
  const used = new Set(pins.map((p) => p.name));
  for (let n = 1; n <= pins.length + 2; n++) {
    const candidate = String(n);
    if (!used.has(candidate)) return candidate;
  }
  return String(pins.length + 1);
}

export function dropPinAt(
  form: ElementFormState,
  side: PinSide,
  cell: number,
  kind: PinKind,
  movingIndex?: number,
): { form: ElementFormState; selected: number | null; moved: boolean } {
  const len = sideLen(form.cols, form.rows, side);
  if (cell < 0 || cell >= len || !isCellFree(form.pins, side, cell, movingIndex)) {
    return { form, selected: movingIndex ?? null, moved: false };
  }
  if (movingIndex !== undefined && movingIndex >= 0 && movingIndex < form.pins.length) {
    const pins = form.pins.map((p, i) => (i === movingIndex ? { ...p, side, cell } : p));
    return { form: { ...form, pins }, selected: movingIndex, moved: true };
  }
  const newPin: GridPinForm = {
    side,
    cell,
    kind,
    name: nextPinName(form.pins),
    caption: "",
  };
  const pins = [...form.pins, newPin];
  return { form: { ...form, pins }, selected: pins.length - 1, moved: true };
}

export function removePin(form: ElementFormState, index: number): ElementFormState {
  if (index < 0 || index >= form.pins.length) return form;
  return {
    ...form,
    pins: form.pins.filter((_, i) => i !== index),
  };
}

export function clampSvgPlace(cols: number, rows: number, svgAt: SvgPlace): SvgPlace {
  const snap = (v: number) => Math.round(v * 10) / 10;
  const w = Math.max(0.2, Math.min(cols, snap(svgAt.w)));
  const h = Math.max(0.2, Math.min(rows, snap(svgAt.h)));
  const x = Math.max(0, Math.min(cols - w, snap(svgAt.x)));
  const y = Math.max(0, Math.min(rows - h, snap(svgAt.y)));
  const angle = ((svgAt.angle % 360) + 360) % 360;
  return { x, y, w, h, angle };
}

export function resizeForm(form: ElementFormState, nextCols: number, nextRows: number): ElementFormState {
  const cols = clampInt(nextCols, MIN_COLS, MAX_CELLS);
  const rows = clampInt(nextRows, MIN_ROWS, MAX_CELLS);
  const pins = form.pins.filter((p) => p.cell < sideLen(cols, rows, p.side));
  return {
    ...form,
    cols,
    rows,
    pins,
    svgAt: clampSvgPlace(cols, rows, form.svgAt),
  };
}

export function turnSvg(svgAt: SvgPlace): SvgPlace {
  return { ...svgAt, angle: (((svgAt.angle + 90) % 360) + 360) % 360 };
}

/**
 * Maps a point in box cell coordinates (x in [0, cols], y in [0, rows])
 * to the nearest border slot `{ side, cell }`.
 */
export function nearestBorderCell(
  cols: number,
  rows: number,
  cellX: number,
  cellY: number,
): { side: PinSide; cell: number } {
  const dTop = Math.abs(cellY);
  const dBottom = Math.abs(rows - cellY);
  const dLeft = Math.abs(cellX);
  const dRight = Math.abs(cols - cellX);
  const min = Math.min(dTop, dBottom, dLeft, dRight);
  const clampCol = Math.max(0, Math.min(cols - 1, Math.floor(cellX)));
  const clampRow = Math.max(0, Math.min(rows - 1, Math.floor(cellY)));
  if (min === dTop) return { side: "top", cell: clampCol };
  if (min === dBottom) return { side: "bottom", cell: clampCol };
  if (min === dLeft) return { side: "left", cell: clampRow };
  return { side: "right", cell: clampRow };
}

export function setPowerPhases(form: ElementFormState, phases: number | null): ElementFormState {
  if (phases === null) {
    return { ...form, powerPhases: null };
  }
  const clamped = clampInt(phases, 1, 3);
  const names =
    clamped === 1 ? ["L", "N"] : clamped === 2 ? ["L1", "L2", "N"] : ["L1", "L2", "L3", "N"];
  const cols = Math.max(form.cols, names.length);
  const kept = form.pins.filter((p) => !(p.side === "top" && p.kind === "power"));
  const occupiedTop = new Set(kept.filter((p) => p.side === "top").map((p) => p.cell));
  const powerPins: GridPinForm[] = [];
  let cell = 0;
  for (let i = 0; i < names.length; i++) {
    while (occupiedTop.has(cell) && cell < cols) {
      cell++;
    }
    if (cell >= MAX_CELLS) break;
    powerPins.push({
      side: "top",
      cell,
      kind: "power",
      name: names[i]!,
      caption: i === 0 ? "Питание" : "",
    });
    occupiedTop.add(cell);
    cell++;
  }
  const finalCols = clampInt(Math.max(cols, ...powerPins.map((p) => p.cell + 1)), MIN_COLS, MAX_CELLS);
  return {
    ...form,
    cols: finalCols,
    pins: [...powerPins, ...kept],
    powerPhases: clamped,
    svgAt: clampSvgPlace(finalCols, form.rows, form.svgAt),
  };
}

export function buildSavePayload(form: ElementFormState): Record<string, unknown> {
  const name = form.name.trim();
  if (!name) {
    throw new Error("У элемента нет названия");
  }
  const hasSvg = form.svg.trim().length > 0;
  const payload: Record<string, unknown> = {
    name,
    prefix: form.prefix.trim(),
    cols: form.cols,
    rows: form.rows,
    pins: form.pins.map((p) => ({
      side: p.side,
      cell: p.cell,
      kind: p.kind,
      name: p.name.trim(),
      caption: p.caption.trim(),
    })),
    fields: form.fields
      .map((f) => ({ name: f.name.trim(), caption: f.caption.trim() }))
      .filter((f) => f.name.length > 0),
    svg: hasSvg ? form.svg : "",
    frameless: form.frameless,
    power_phases: form.powerPhases,
  };
  if (form.id) {
    payload.id = form.id;
  }
  if (hasSvg) {
    payload.svg_at = clampSvgPlace(form.cols, form.rows, form.svgAt);
  }
  return payload;
}
