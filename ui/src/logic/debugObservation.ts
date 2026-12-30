import { createContext } from "react";
import type { LogicView } from "@crab/shared/api";

export type DebugObservationMode = "all" | "sheet" | "point";

export const ObservedBlocksContext = createContext<ReadonlySet<string>>(new Set());

function blockOf(port: string): string {
  return port.split(".", 1)[0];
}

/** Incoming wires are watched at the original output, not copied per destination.
 * Do not follow neighbors recursively. Explicit signals stay selected across sheets. */
export function observationPorts(
  view: Pick<LogicView, "blocks" | "links">,
  mode: DebugObservationMode,
  sheet: number,
  blocks: ReadonlySet<string>,
  signals: ReadonlySet<string>,
): string[] | null {
  if (mode === "all") return null;
  const selected = mode === "sheet"
    ? new Set(view.blocks.filter(b => b.sheet === sheet).map(b => b.id))
    : blocks;
  const ports = new Set(mode === "point" ? signals : []);
  for (const b of view.blocks) {
    if (selected.has(b.id)) for (const p of b.outputs) ports.add(b.id + "." + p.name);
  }
  for (const l of view.links) {
    if (selected.has(blockOf(l.to)) || selected.has(blockOf(l.from))) ports.add(l.from);
  }
  return [...ports].sort();
}
