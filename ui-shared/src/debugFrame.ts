import type { DebugFrame, SimFrame, SimPort } from "./api";

/**
 * The debug link's frame as the simulation frame the canvas already shows: live values of the
 * board land on the same `block.port` keys, so the schematic draws them without a second path.
 */
export function debugToSimFrame(frame: DebugFrame): SimFrame {
  const ports: Record<string, SimPort> = {};
  for (const [key, port] of Object.entries(frame.ports)) {
    const hint = port.forced ? { forced: true, hint: "Форсировано вручную" } : {};
    const v = port.value;
    if (typeof v === "boolean") ports[key] = {
      value: v, edit: "bool", ...hint,
      ...(port.pulseTimes && { pulseTimes: port.pulseTimes }),
      ...(port.hz !== undefined && { hz: port.hz }),
      ...(port.changing && { changing: true }),
    };
    else if (typeof v === "number") ports[key] = { value: v, edit: "number", ...hint };
    else if (typeof v === "string") ports[key] = { value: v, ...hint };
  }
  return { running: true, time_ms: 0, speed: 1, notes: [], ports };
}
