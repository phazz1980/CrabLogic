import type { ElemType, ScalarValue, StructVar } from "../api";

export const ELEM_TYPES: ElemType[] = ["bool", "int", "float", "byte", "string"];

/**
 * A value typed for an element of type `ty`; `undefined` when the text does not fit. The same rules
 * as the egui windows: bool is 0/1/true/false, byte is 0..255.
 */
export function parseScalar(ty: ElemType, text: string): ScalarValue | undefined {
  const t = text.trim();
  const n = Number(t.replace(",", "."));
  const isNumber = t !== "" && Number.isFinite(n);
  switch (ty) {
    case "bool":
      if (t === "1" || t === "true") return true;
      if (t === "0" || t === "false") return false;
      return undefined;
    case "int":
      return isNumber && Number.isInteger(n) ? n : undefined;
    case "byte":
      return isNumber && Number.isInteger(n) && n >= 0 && n <= 255 ? n : undefined;
    case "float":
      return isNumber ? n : undefined;
    case "string":
      return text;
  }
}

/** Text of a value for an input: bool as 1/0. */
export function scalarText(value: ScalarValue | undefined): string {
  if (value === undefined) return "";
  if (typeof value === "boolean") return value ? "1" : "0";
  return String(value);
}

/**
 * Initial values of an array, one per line; empty lines at the end are dropped. Returns the values,
 * or the number (from 1) of the first line that does not fit the type.
 */
export function parseItems(ty: ElemType, text: string): ScalarValue[] | { badLine: number } {
  const lines = text.split(/\r?\n/);
  while (lines.length > 0 && lines[lines.length - 1].trim() === "") lines.pop();
  const items: ScalarValue[] = [];
  for (let i = 0; i < lines.length; i++) {
    const v = parseScalar(ty, lines[i]);
    if (v === undefined) return { badLine: i + 1 };
    items.push(v);
  }
  return items;
}

/** «name {field: type, ...}» as the row of a structure shows it (as in egui). */
export function structCaption(st: StructVar): string {
  const fields = (st.field ?? []).map((f) => `${f.name}: ${f.type}`);
  return `${st.name} {${fields.join(", ")}}`;
}
