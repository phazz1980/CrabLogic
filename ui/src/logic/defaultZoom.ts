export type LogicZoomChoice = "fit" | 50 | 75 | 100 | 125 | 150 | 200;

export const DEFAULT_LOGIC_ZOOM: LogicZoomChoice = 100;

export const LOGIC_ZOOM_OPTIONS: readonly { value: LogicZoomChoice; label: string }[] = [
  { value: 50, label: "50%" },
  { value: 75, label: "75%" },
  { value: 100, label: "100%" },
  { value: 125, label: "125%" },
  { value: 150, label: "150%" },
  { value: 200, label: "200%" },
  { value: "fit", label: "По размеру схемы" },
];

const STORAGE_KEY = "crablogic.logicZoom";

function isLogicZoomChoice(value: unknown): value is LogicZoomChoice {
  return LOGIC_ZOOM_OPTIONS.some((opt) => opt.value === value);
}

/** Parses a string from a select control or raw storage into a valid zoom choice. */
export function parseLogicZoom(raw: string): LogicZoomChoice {
  const trimmed = raw.trim();
  if (trimmed === "fit") return "fit";
  const num = Number(trimmed);
  return Number.isFinite(num) && isLogicZoomChoice(num) ? num : DEFAULT_LOGIC_ZOOM;
}

/** Reads the saved canvas zoom choice; returns 100% when missing or invalid. */
export function loadLogicZoom(): LogicZoomChoice {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_LOGIC_ZOOM;
    const parsed: unknown = JSON.parse(raw);
    if (isLogicZoomChoice(parsed)) return parsed;
    if (typeof parsed === "string") return parseLogicZoom(parsed);
    return DEFAULT_LOGIC_ZOOM;
  } catch {
    try {
      const raw = window.localStorage.getItem(STORAGE_KEY);
      return raw ? parseLogicZoom(raw) : DEFAULT_LOGIC_ZOOM;
    } catch {
      return DEFAULT_LOGIC_ZOOM;
    }
  }
}

/** Persists the chosen canvas zoom in localStorage. */
export function saveLogicZoom(choice: LogicZoomChoice): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(choice));
  } catch {
    // Ignore storage quota / privacy restrictions; active state still applies.
  }
}

/** Numeric React Flow zoom factor, or null when "fit" should fit all blocks. */
export function logicZoomFactor(choice: LogicZoomChoice): number | null {
  return choice === "fit" ? null : choice / 100;
}

/** Human-readable Russian label for tooltips and summaries. */
export function logicZoomLabel(choice: LogicZoomChoice): string {
  return choice === "fit" ? "по размеру схемы" : `${choice}%`;
}

/** Bounding-box center of all blocks on `sheet`, or null when the sheet has no blocks. */
export function sheetBlocksCenter(
  blocks: readonly { sheet: number; x: number; y: number; w: number; h: number }[],
  sheet: number,
): { x: number; y: number } | null {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;

  for (const b of blocks) {
    if (b.sheet !== sheet) continue;
    minX = Math.min(minX, b.x);
    minY = Math.min(minY, b.y);
    maxX = Math.max(maxX, b.x + b.w);
    maxY = Math.max(maxY, b.y + b.h);
  }

  if (!Number.isFinite(minX)) return null;
  return { x: (minX + maxX) / 2, y: (minY + maxY) / 2 };
}
