import type { SheetInfo, ViewBlock } from "../api";

/** Sheets shown as tabs: the ones of the project, the empty ones made in this session, and sheet 1. */
export function sheetNumbers(sheets: SheetInfo[], blocks: ViewBlock[], extra: Iterable<number>): number[] {
  const all = new Set<number>([1, ...extra]);
  for (const s of sheets) all.add(s.number);
  for (const b of blocks) all.add(b.sheet);
  return [...all].sort((a, b) => a - b);
}

/** Number of a new sheet: one after the last. */
export function nextSheet(numbers: number[]): number {
  return numbers.reduce((max, n) => Math.max(max, n), 0) + 1;
}

/** Empty sheets kept in the editor follow a swap of two sheets. */
export function swapExtra(extra: number[], a: number, b: number): number[] {
  return extra.map((n) => (n === a ? b : n === b ? a : n));
}

/** The sheet next to `sheet` in the tab order, or undefined at the end. */
export function neighbour(numbers: number[], sheet: number, delta: -1 | 1): number | undefined {
  const i = numbers.indexOf(sheet);
  return i < 0 ? undefined : numbers[i + delta];
}

/** A sheet has something to lose on deletion: blocks, or a name, comment or flag of its own. */
export function sheetHasContent(sheet: number, sheets: SheetInfo[], blocks: ViewBlock[]): boolean {
  if (blocks.some((b) => b.sheet === sheet)) return true;
  const info = sheets.find((s) => s.number === sheet);
  return info !== undefined && (info.name !== "" || info.comment !== "" || info.background || info.disabled);
}

/** Text of a tab: the number, and the name after it when the sheet has one. */
export function tabLabel(sheet: number, info: SheetInfo | undefined): string {
  return info?.name ? `${sheet} · ${info.name}` : String(sheet);
}
