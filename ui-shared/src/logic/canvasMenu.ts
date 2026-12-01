import type { PortTy, SheetInfo, ViewPort } from "../api";

/** A command of the shared command set: name and arguments. */
export type Command = [string, Record<string, unknown>];

/** An entry of a canvas menu: either commands to run or a window to open. */
export interface CanvasMenuEntry {
  label: string;
  commands?: Command[];
  /** Opens something instead of running commands (properties, the constant window). */
  open?: "properties" | "const" | "link";
  danger?: boolean;
}

/** A block of the menu and its place: a move to another sheet keeps the place. */
export interface BlockAt {
  id: string;
  x: number;
  y: number;
}

/**
 * Menu of a block, as in the egui editor: properties, move to another sheet (or a new one) and
 * delete. A block that is part of the selection takes the whole selection with it.
 */
export function blockMenu(
  group: BlockAt[],
  sheets: SheetInfo[],
  current: number,
): CanvasMenuEntry[] {
  const entries: CanvasMenuEntry[] = [];
  if (group.length === 1) entries.push({ label: "Свойства…", open: "properties" });
  const next = Math.max(0, ...sheets.map((s) => s.number)) + 1;
  for (const s of sheets) {
    if (s.number === current) continue;
    entries.push({
      label: `Перенести на лист ${s.number}. ${s.title}`,
      commands: group.map(({ id, x, y }) => ["move_block", { id, x, y, sheet: s.number }]),
    });
  }
  entries.push({
    label: `Перенести на новый лист ${next}`,
    commands: group.map(({ id, x, y }) => ["move_block", { id, x, y, sheet: next }]),
  });
  entries.push({
    label: group.length > 1 ? `Удалить (${group.length})` : "Удалить",
    // A tag stays in the project when its block leaves the sheet, like the Delete key.
    commands: group.map(({ id }) => ["delete_from_sheet", { id }]),
    danger: true,
  });
  return entries;
}

/** Menu of a link: its target input is unique, so the link is named by it. */
export function linkMenu(target: string): CanvasMenuEntry[] {
  return [{ label: "Удалить связь", commands: [["disconnect", { to: target }]], danger: true }];
}

/** Menu of a port: a constant on an input, inversion of a logical port. */
export const LINK_OTHER_SHEET = "Соединить с блоком на другом листе…";

export function portMenu(block: string, port: ViewPort, side: "in" | "out"): CanvasMenuEntry[] {
  const ref = `${block}.${port.name}`;
  const entries: CanvasMenuEntry[] = [];
  if (side === "in") {
    entries.push({ label: port.value != null ? "Изменить константу…" : "Задать константу…", open: "const" });
    if (port.value != null) {
      entries.push({
        label: "Убрать константу",
        commands: [["set_input_const", { input: ref, value: null }]],
      });
    }
  }
  if (port.ty === "bool") {
    entries.push({
      label: port.inverted ? "Снять инверсию" : "Инвертировать",
      commands: [["invert_port", { port: ref, output: side === "out", on: !port.inverted }]],
    });
  }
  // One sheet is shown at a time: a link to another sheet is chosen from a list.
  entries.push({ label: LINK_OTHER_SHEET, open: "link" });
  return entries;
}

/**
 * A constant typed for an input of type `ty`, as the JSON value of the command; `undefined` when
 * the text does not fit the type. Same rules as the egui editor (`parse_const`).
 */
export function parseConst(ty: PortTy, text: string): boolean | number | string | undefined {
  const t = text.trim();
  const number = Number(t.replace(",", "."));
  const isNumber = t !== "" && Number.isFinite(number);
  switch (ty) {
    case "bool":
      if (t === "1" || t === "true") return true;
      if (t === "0" || t === "false") return false;
      return undefined;
    case "int":
      return isNumber && Number.isInteger(number) ? number : undefined;
    case "float":
      return isNumber ? number : undefined;
    case "string":
      return text;
    case "number":
      return isNumber ? number : undefined;
    default:
      // Any type: a number when it reads as one, a logical value, otherwise text (`5s`, a name).
      if (t === "true" || t === "false") return t === "true";
      return isNumber ? number : t === "" ? undefined : t;
  }
}
