// Shared pieces of tags and variables: drag types, focus requests, variable types.

import type { PortTy, ViewBlock } from "../api";

/** MIME type of a tag dragged from the project tree onto the canvas (value: tag id). */
export const TAG_DRAG_TYPE = "application/crablogic-tag";
/** MIME type of a variable dragged from the project tree onto the canvas (value: name). */
export const VAR_DRAG_TYPE = "application/crablogic-var";
/** A structure of the tree dragged onto a sheet: a «Структура: чтение» block of it. */
export const STRUCT_DRAG_TYPE = "application/crablogic-struct";
/** Number of an enabled UART dragged from the project tree to the canvas. */
export const UART_DRAG_TYPE = "application/crablogic-uart";

/** What the tree or a report asks the canvas to find: a tag by id, a variable by name, or a block by id. */
export type FocusTarget =
  | { kind: "tag"; id: string }
  | { kind: "var"; name: string }
  | { kind: "block"; id: string };

/** One request to find a block; the nonce makes a repeated request count again. */
export interface FocusRequest {
  target: FocusTarget;
  nonce: number;
}

/** Same project rule as crab_core::vars::is_valid_var_name. */
export function isVariableName(name: string): boolean {
  return name.length > 0 && !/^\p{White_Space}|\p{White_Space}$/u.test(name) && !/\p{Cc}/u.test(name);
}

/** Types of the variables, as `set_variable` takes them. */
export const VARIABLE_TYPES: readonly string[] = [
  "bool",
  "char",
  "byte",
  "short",
  "word",
  "int",
  "unsigned int",
  "long",
  "unsigned long",
  "long long",
  "unsigned long long",
  "int8_t",
  "uint8_t",
  "int16_t",
  "uint16_t",
  "int32_t",
  "uint32_t",
  "int64_t",
  "uint64_t",
  "float",
  "double",
  "String",
];

export const DEFAULT_VARIABLE_TYPE = "int32_t";
const SELECTABLE_VARIABLE_TYPES: readonly string[] = [
  "bool", "int8_t", "uint8_t", "int16_t", "uint16_t", "int32_t", "uint32_t", "int64_t", "uint64_t", "float", "String",
];

export function isSelectableVariableType(type: string): boolean {
  return SELECTABLE_VARIABLE_TYPES.includes(type);
}

/** Keep a legacy type visible only as the stored value; never offer it for selection. */
export function variableTypeChoices(current: string | undefined): readonly string[] {
  return current && !isSelectableVariableType(current) ? [current, ...SELECTABLE_VARIABLE_TYPES] : SELECTABLE_VARIABLE_TYPES;
}

/** Port type of a variable's read or write block, from the variable type. */
export function variablePortTy(ty: string): PortTy {
  if (ty === "bool") return "bool";
  if (ty === "String") return "string";
  if (ty === "float" || ty === "double") return "float";
  return "int";
}

/** Block kinds offered by the "+" of the inputs and outputs groups. */
export const INPUT_TAG_TYPES: readonly string[] = ["digital_in", "analog_in"];
export const OUTPUT_TAG_TYPES: readonly string[] = ["digital_out", "pwm_out"];

/**
 * The block a focus target points at: a tag's block by its id, a variable's first
 * read or write block by its name. Undefined when the target is not on any sheet.
 */
export function findFocusBlock(blocks: ViewBlock[], target: FocusTarget): ViewBlock | undefined {
  if (target.kind === "block") return blocks.find((b) => b.id === target.id);
  if (target.kind === "tag") {
    return blocks.find((b) => b.id === target.id) ?? blocks.find((b) => b.tag === target.id);
  }
  return blocks.find(
    (b) => (b.shape === "get" || b.shape === "set") && b.label === target.name,
  );
}
