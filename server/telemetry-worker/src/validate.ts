// Pure validation of the telemetry packet. No I/O here, so it is easy to test.

export const MAX_BODY_BYTES = 8192;
export const MAX_EVENTS = 50;
export const MAX_ARRAY = 30;
export const EVENT_TYPES = ["install", "ping", "board", "features", "error"] as const;

const ID_RE = /^[0-9a-fA-F-]{16,64}$/;
const VALUE_RE = /^[a-z0-9_.-]{1,40}$/;
const KEY_RE = /^[a-z0-9_]{1,40}$/;

export type Scalar = number | boolean | string;
export type Fields = Record<string, Scalar | string[]>;
export interface Event {
  type: (typeof EVENT_TYPES)[number];
  data: Fields;
}
export interface Packet {
  install_id: string;
  events: Event[];
}

function validValue(x: unknown): x is Scalar {
  return (
    (typeof x === "number" && Number.isFinite(x)) ||
    typeof x === "boolean" ||
    (typeof x === "string" && VALUE_RE.test(x))
  );
}

/** Returns a packet or an error string. Any violation rejects the whole packet. */
export function validatePacket(body: string): Packet | string {
  if (new TextEncoder().encode(body).length > MAX_BODY_BYTES) return "too_large";
  let j: any;
  try {
    j = JSON.parse(body);
  } catch {
    return "bad_json";
  }
  if (!j || typeof j !== "object" || Array.isArray(j)) return "bad_shape";
  if (typeof j.install_id !== "string" || !ID_RE.test(j.install_id)) return "bad_install_id";
  if (j.v !== 1) return "bad_version";
  if (!Array.isArray(j.events) || j.events.length < 1 || j.events.length > MAX_EVENTS) return "bad_events";
  const events: Event[] = [];
  for (const e of j.events) {
    if (!e || typeof e !== "object" || Array.isArray(e)) return "bad_event";
    if (!(EVENT_TYPES as readonly string[]).includes(e.type)) return "bad_type";
    const data: Fields = {};
    for (const [k, v] of Object.entries(e)) {
      if (k === "type") continue;
      if (!KEY_RE.test(k)) return "bad_key";
      if (Array.isArray(v)) {
        if (v.length > MAX_ARRAY || !v.every((s) => typeof s === "string" && VALUE_RE.test(s))) return "bad_array";
        data[k] = v as string[];
      } else if (validValue(v)) {
        data[k] = v;
      } else {
        return "bad_value";
      }
    }
    events.push({ type: e.type, data });
  }
  return { install_id: j.install_id, events };
}
