// What is selected on the panel: a device, a wire, a label or a free text. Items of a sheet
// and hits of the pointer map to a selection; the right panel and the sheet read it.

import type { PanelHit, SheetItem } from "../api";

export type PanelSelection =
  | { kind: "device"; id: string }
  | { kind: "wire"; key: string }
  | { kind: "label"; key: string }
  | { kind: "text"; id: number }
  /** A break point of a wire: `index` is its place in the wire's order. */
  | { kind: "point"; key: string; index: number }
  | null;

/** The device a part belongs to: `K1/coil` is the device `K1` (a part selects its device, as in egui). */
export function ownerOf(device: string): string {
  const at = device.indexOf("/");
  return at < 0 ? device : device.slice(0, at);
}

/** The selection a hit of the pointer means; null for a hit that selects nothing. */
export function selectionOfHit(hit: PanelHit | null): PanelSelection {
  if (!hit) return null;
  switch (hit.what) {
    case "symbol":
    case "line_row":
    case "port":
      return { kind: "device", id: ownerOf(hit.device) };
    case "wire":
      return { kind: "wire", key: hit.key };
    case "point":
      return { kind: "point", key: hit.key, index: hit.index };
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
    return { kind: "device", id: ownerOf(item.device) };
  }
  if (item.kind === "wire" && item.key) return { kind: "wire", key: item.key };
  if (item.kind === "point" && item.key && item.index !== undefined) return { kind: "point", key: item.key, index: item.index };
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
    case "point":
      return b.kind === "point" && b.key === a.key && b.index === a.index;
  }
}

/** Whether an item of a sheet is the selected element. */
export function itemIsSelected(item: SheetItem, selection: PanelSelection): boolean {
  if (!selection) return false;
  return sameSelection(selectionOfItem(item), selection);
}

/** A group of the panel: the devices and wires inside a rubber-band frame (keys as the items have them). */
export interface PanelGroup {
  devices: string[];
  wires: string[];
}

/** Whether a sheet item is a member of the group: its device, or its wire key. */
export function itemInGroup(item: SheetItem, group: PanelGroup): boolean {
  if (item.kind === "wire") return !!item.key && group.wires.includes(item.key);
  return (item.kind === "symbol" || item.kind === "line_row") && !!item.device && group.devices.includes(ownerOf(item.device));
}

/**
 * Layout keys a nudge (arrow keys) moves: the symbols of the selected device or group, without
 * contact tables; a selected free text or label moves by its own key. Each key once.
 */
export function nudgeKeys(items: SheetItem[], selection: PanelSelection, group: PanelGroup | null): string[] {
  if (!group && selection?.kind === "text") return [`text:${selection.id}`];
  if (!group && selection?.kind === "label") return [selection.key];
  const devices = group ? group.devices : selection?.kind === "device" ? [selection.id] : [];
  const keys = new Set<string>();
  for (const item of items) {
    if (item.kind !== "symbol" && item.kind !== "line_row") continue;
    if (!item.key || !item.device || item.device.endsWith("/table")) continue;
    if (devices.includes(ownerOf(item.device))) keys.add(item.key);
  }
  return [...keys];
}

/** What Delete removes, in order: a group's wires first (a device removal may cut them), then its devices. */
export function deleteTargets(selection: PanelSelection, group: PanelGroup | null): PanelSelection[] {
  if (!group) return selection ? [selection] : [];
  return [
    ...group.wires.map((key): PanelSelection => ({ kind: "wire", key })),
    ...group.devices.map((id): PanelSelection => ({ kind: "device", id })),
  ];
}

/** The group a selection stands for: a single device or wire becomes a group of one, others none. */
function groupOfSelection(selection: PanelSelection): PanelGroup {
  return {
    devices: selection?.kind === "device" ? [selection.id] : [],
    wires: selection?.kind === "wire" ? [selection.key] : [],
  };
}

/**
 * Ctrl+click: adds the picked device or wire to the group (the single selection joins it), or takes
 * it out when it is already there. Null when the group becomes empty or the pick cannot be grouped.
 */
export function toggleInGroup(selection: PanelSelection, group: PanelGroup | null, picked: PanelSelection): PanelGroup | null {
  if (picked?.kind !== "device" && picked?.kind !== "wire") return null;
  const base = group ?? groupOfSelection(selection);
  const list = picked.kind === "device" ? base.devices : base.wires;
  const id = picked.kind === "device" ? picked.id : picked.key;
  const next = list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
  const result = picked.kind === "device" ? { ...base, devices: next } : { ...base, wires: next };
  return result.devices.length + result.wires.length > 0 ? result : null;
}

/** Ctrl+frame: what the frame found is added to the group (or to the single selection). */
export function mergeGroups(selection: PanelSelection, group: PanelGroup | null, found: PanelGroup): PanelGroup {
  const base = group ?? groupOfSelection(selection);
  return {
    devices: [...new Set([...base.devices, ...found.devices])],
    wires: [...new Set([...base.wires, ...found.wires])],
  };
}
