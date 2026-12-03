/** Sentinel value of «Питается от» when a device is disconnected (not fed by anything). */
export const NOT_CONNECTED = "?";

export interface FeederDeviceLike {
  id: string;
  kind: string;
  comment?: string;
  load: string;
  from: string;
  free?: boolean;
}

/** A device in a list: `−Q2.1`, or `−Q2.1 — насос подпитки` with a comment. */
export function designationLabel(d: { id: string; comment?: string }): string {
  return d.comment ? `−${d.id} — ${d.comment}` : `−${d.id}`;
}

const FEEDER_KINDS = new Set([
  "feed",
  "breaker",
  "rcd",
  "fuse",
  "switch",
  "psu",
  "contactor",
  "relay",
  "terminal",
]);

/** Selected value of «Питается от» for `device`: feeder id, `""` (feed), or `NOT_CONNECTED`. */
export function feederValue(devices: FeederDeviceLike[], device: FeederDeviceLike): string {
  const feeder = devices.find((d) => d.load === device.id)?.id ?? device.from ?? "";
  return device.free && feeder === "" ? NOT_CONNECTED : feeder;
}

/** Options for «Питается от» (empty `""` for straight from feed is rendered by `ChoiceField`). */
export function feederOptions(
  devices: FeederDeviceLike[],
  device: FeederDeviceLike,
): { value: string; label: string }[] {
  return [
    { value: NOT_CONNECTED, label: "Отключен" },
    ...devices
      .filter((d) => d.id !== device.id && FEEDER_KINDS.has(d.kind))
      .map((d) => ({ value: d.id, label: designationLabel(d) })),
  ];
}

/** Payload for `reconnect_panel_device` from the selected «Питается от» option. */
export function reconnectFeederArgs(
  id: string,
  fedBy: string,
): { id: string; disconnected: true } | { id: string; fed_by: string | null } {
  return fedBy === NOT_CONNECTED ? { id, disconnected: true } : { id, fed_by: fedBy || null };
}
