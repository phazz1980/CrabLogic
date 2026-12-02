// Edits of the panel that several views start: delete a selected element, read a text's place.

import * as api from "../api";
import type { PanelSelection } from "./selection";

/**
 * Deletes the selected element of the panel: a device after a confirmation, a wire, a text, a break point.
 * A label cannot be deleted. Returns true when something was removed.
 */
export async function deleteSelection(sel: PanelSelection): Promise<boolean> {
  if (!sel) return false;
  switch (sel.kind) {
    case "device":
      if (!window.confirm(`Удалить устройство ${sel.id} из щита?`)) return false;
      await api.runCommand("remove_panel_device", { id: sel.id });
      return true;
    case "wire":
      await api.panelDeleteWire(sel.key);
      return true;
    case "text":
      await api.runCommand("set_panel_text", { text_id: sel.id, remove: true });
      return true;
    case "point":
      await api.panelLayoutEdit({ kind: "remove_point", key: sel.key, point: sel.index });
      return true;
    case "label":
      return false;
  }
}

/** The place of a free text in millimetres, as `get_panel` lists it. */
export async function textPlace(id: number): Promise<{ x_mm: number; y_mm: number }> {
  const panel = (await api.runCommand("get_panel", {})) as {
    texts?: { text_id: number; x_mm: number; y_mm: number }[];
  };
  const found = panel.texts?.find((t) => t.text_id === id);
  if (!found) throw new Error(`на листах нет надписи ${id}`);
  return { x_mm: found.x_mm, y_mm: found.y_mm };
}
