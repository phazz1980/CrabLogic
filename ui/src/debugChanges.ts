import * as api from "@crab/shared/api";
import { durationMs, durationText } from "@crab/shared/logic/duration";

export type Change = Pick<api.DebugParam, "name" | "label" | "kind" | "default_value" | "value"> & {
  block: string;
  blockKind: string;
};

export type WriteParam = (session: string, block: string, blockKind: string, param: api.DebugParam,
  value: number | boolean | null) => ReturnType<typeof api.debugSetParam>;

export function recordChange(rows: Change[], next: Change): Change[] {
  const others = rows.filter(r => r.block !== next.block || r.name !== next.name);
  return next.default_value === next.value ? others : [...others, next];
}

function validValue(kind: string, value: unknown) {
  return kind === "bool" ? typeof value === "boolean" :
    typeof value === "number" && Number.isFinite(value) &&
    (kind === "float" || ((kind === "int" || kind === "duration") && Number.isSafeInteger(value)));
}

export function readChanges(storage: Storage, path: string): Change[] {
  const rows = JSON.parse(storage.getItem("crab.debug.changes.v1:" + path) ?? "[]");
  if (!Array.isArray(rows) || !rows.every(r => r && typeof r.block === "string" &&
      typeof r.blockKind === "string" && typeof r.label === "string" && typeof r.name === "string" &&
      validValue(r.kind, r.value) && validValue(r.kind, r.default_value))) {
    throw new Error("Не удалось прочитать сохранённые параметры отладки.");
  }
  return rows;
}

export function storeChanges(storage: Storage, path: string, rows: Change[]) {
  const key = "crab.debug.changes.v1:" + path;
  if (rows.length) storage.setItem(key, JSON.stringify(rows));
  else storage.removeItem(key);
}

export function displayValue(row: Change, value: Change["value"]) {
  if (typeof value === "boolean") return value ? "Да" : "Нет";
  return row.kind === "duration" ? durationText(value) : String(value);
}

/** Reject stale drafts before submitting anything. The controller uses f32. */
export function projectCommands(rows: Change[], blocks: Map<string, api.BlockInfo>) {
  const grouped = new Map<string, Map<string, unknown>>();
  for (const row of rows) {
    const info = blocks.get(row.block);
    const field = info?.params.find(p => p.name === row.name);
    let current = field?.value;
    if (row.kind === "duration" && typeof current === "string") current = durationMs(current);
    if (row.kind === "float" && typeof current === "number") current = Math.fround(current);
    const equal = (v: Change["value"]) => current === (row.kind === "float" ? Math.fround(Number(v)) : v);
    if (info?.kind !== row.blockKind || field?.kind !== row.kind || field.as_input ||
        (!equal(row.default_value) && !equal(row.value))) {
      throw new Error("Параметр " + row.block + "." + row.name + " изменился в проекте. Снимите с него отметку.");
    }
    if (equal(row.value)) continue;
    const params = grouped.get(row.block) ?? new Map<string, unknown>();
    params.set(row.name, row.kind === "duration" ? durationText(Number(row.value)) : row.value);
    grouped.set(row.block, params);
  }
  return Array.from(grouped, ([id, params]) => ({ name: "set_params", args: { id, params: Object.fromEntries(params) } }));
}

export async function saveChanges(rows: Change[], project: Pick<api.Status, "name" | "path">,
  disconnect: () => Promise<void>) {
  if (!rows.length) return;
  const blocks = new Map<string, api.BlockInfo>();
  for (const id of new Set(rows.map(r => r.block))) blocks.set(id, await api.blockInfo(id));
  const commands = projectCommands(rows, blocks);
  // Keep the active session until all selected rows have been validated.
  await disconnect();
  const current = await api.status();
  if (current.path !== project.path || current.name !== project.name) throw new Error("Открыт другой проект.");
  if (commands.length) await api.runCommands(commands);
  if (!project.path) return;
  try {
    await api.saveProject();
  } catch (e) {
    // runCommands is a single undo step. Leave the user's older edits in place.
    if (commands.length) await api.undo();
    throw e;
  }
}
