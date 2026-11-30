// What is selected on the panel: a device, a wire, a label or a free text. Items of a sheet
// and hits of the pointer map to a selection; the right panel and the sheet read it.

import type { PanelHit, SheetItem } from "@/api";

export type PanelSelection =
  | { kind: "device"; id: string }
  | { kind: "wire"; key: string }
  | { kind: "label"; key: string }
  | { kind: "text"; id: number }
  | null;

/** The selection a hit of the pointer means; null for a hit that selects nothing. */
export function selectionOfHit(hit: PanelHit | null): PanelSelection {
  if (!hit) return null;
  switch (hit.what) {
    case "symbol":
    case "line_row":
    case "port":
      return { kind: "device", id: hit.device };
    case "wire":
    case "bend":
    case "jog":
      return { kind: "wire", key: hit.key };
    case "label":
      return { kind: "label", key: hit.key };
    case "text":
      return { kind: "text", id: hit.id };
    default:
      return null;
  }
}

/** The selection of an item of a sheet; a bus selects nothing. */
export function selectionOfItem(item: SheetItem): PanelSelection {
  if ((item.kind === "symbol" || item.kind === "line_row") && item.device) {
    return { kind: "device", id: item.device };
  }
  if (item.kind === "wire" && item.key) return { kind: "wire", key: item.key };
  if (item.kind === "label" && item.key) {
    // A free text is a label under the key `text:<id>`: it is selected as a text.
    const id = /^text:(\d+)$/.exec(item.key);
    return id ? { kind: "text", id: Number(id[1]) } : { kind: "label", key: item.key };
  }
  return null;
}

/** Whether two selections are the same element. */
export function sameSelection(a: PanelSelection, b: PanelSelection): boolean {
  if (!a || !b) return a === b;
  switch (a.kind) {
    case "device":
      return b.kind === "device" && b.id === a.id;
    case "text":
      return b.kind === "text" && b.id === a.id;
    case "wire":
      return b.kind === "wire" && b.key === a.key;
    case "label":
      return b.kind === "label" && b.key === a.key;
  }
}

/** Whether an item of a sheet is the selected element. */
export function itemIsSelected(item: SheetItem, selection: PanelSelection): boolean {
  if (!selection) return false;
  return sameSelection(selectionOfItem(item), selection);
}
