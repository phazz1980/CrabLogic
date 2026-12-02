// What Ctrl+C and «Копировать» take: the devices of the selection, or of the group that holds it.

import type { PanelGroup, PanelSelection } from "./selection";
import { ownerOf } from "./selection";

/** Device ids to copy: the group's devices when a group is selected, else the selected device; none otherwise. */
export function copyTargets(selection: PanelSelection, group: PanelGroup | null): string[] {
  const ids = group ? group.devices : selection?.kind === "device" ? [selection.id] : [];
  return [...new Set(ids.map(ownerOf))].filter((id) => id !== "");
}
