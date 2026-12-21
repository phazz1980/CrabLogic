// In-memory logic model used outside Tauri: the pump example, a small library, tags and
// variables, and the edit commands of the contract (move, connect, disconnect, remove, add,
// set_params, tag and variable commands). Sizes follow the rule of `canvas/geometry.rs::size`.

import type {
  ArrayVar,
  ExpanderItem,
  StructVar,
  UartConfig,
  BlockInfo,
  IoPoint,
  LibraryItem,
  LogicView,
  ParamInfo,
  PortTy,
  SheetInfo,
  Tree,
  ViewBlock,
  ViewLink,
  ViewPort,
  ViewShape,
} from "../api";
import { isVariableName, VARIABLE_TYPES, variablePortTy } from "./tags";

/** Named sheets of the pump example; `sheets` of the state change with `sheet_edit`. */
const SHEETS: MockSheet[] = [
  { number: 1, name: "Насос", comment: "", background: false, disabled: false },
  { number: 2, name: "Аварии", comment: "", background: false, disabled: false },
];

/** An I²C expander of the mock project, as the tree shows it. */
type MockExpander = Omit<ExpanderItem, "taken">;

const EXPANDER_CHIPS: Record<string, { name: string; pins: number; addresses: number[] }> = {
  pcf8574: { name: "PCF8574", pins: 8, addresses: [32, 33, 34, 35, 36, 37, 38, 39] },
  pcf8574a: { name: "PCF8574A", pins: 8, addresses: [56, 57, 58, 59, 60, 61, 62, 63] },
  pcf8575: { name: "PCF8575", pins: 16, addresses: [32, 33, 34, 35, 36, 37, 38, 39] },
};

interface MockSheet {
  number: number;
  name: string;
  comment: string;
  background: boolean;
  disabled: boolean;
}

/** Sheets for the view and the tree: named ones and every sheet a block stands on. */
function sheetList(s: MockState): SheetInfo[] {
  const numbers = new Set<number>([...s.sheets.map((x) => x.number), ...s.blocks.map((b) => b.sheet)]);
  return [...numbers]
    .sort((a, b) => a - b)
    .map((number) => {
      const info = s.sheets.find((x) => x.number === number);
      const name = info?.name ?? "";
      return {
        number,
        title: name || `Лист ${number}`,
        name,
        comment: info?.comment ?? "",
        background: info?.background ?? false,
        disabled: info?.disabled ?? false,
      };
    });
}

const HEAD_H = 20;
const ROW_H = 20;
const TAG_H = 20;
const GRID = 10;

interface PortDef {
  name: string;
  ty: PortTy;
}

interface KindDef {
  name: string;
  group: string;
  description: string;
  symbol: string;
  shape: ViewShape;
  inputs: PortDef[];
  outputs: PortDef[];
  params: ParamInfo[];
}

interface ParamOpts {
  min?: number;
  max?: number;
  choices?: { value: unknown; label: string }[];
  description?: string;
  as_input?: boolean;
}

function param(name: string, label: string, kind: ParamInfo["kind"], value: unknown, opts: ParamOpts = {}): ParamInfo {
  return {
    name,
    label,
    kind,
    value,
    default: value,
    min: opts.min ?? null,
    max: opts.max ?? null,
    choices: opts.choices ?? [],
    description: opts.description ?? "",
    as_input: opts.as_input ?? false,
  };
}

const bools = (...names: string[]): PortDef[] => names.map((name) => ({ name, ty: "bool" }));
const nums = (...names: string[]): PortDef[] => names.map((name) => ({ name, ty: "number" }));

/** Library of the mock: common kinds of `library/`. */
const KINDS: Record<string, KindDef> = {
  uart_control: {
    name: "Управление UART",
    description: "Управление параметрами включённого UART.",
    group: "UART",
    symbol: "UART CTRL",
    shape: "box",
    inputs: [...nums("new_speed"), { name: "new_format", ty: "string" }, ...bools("apply")],
    outputs: [...nums("baud"), ...bools("ok")],
    params: [param("port", "Порт", "int", 1)],
  },
  and: {
    name: "И",
    group: "Базовые элементы",
    description: "Истина, если все входы истинны.",
    symbol: "&",
    shape: "box",
    inputs: bools("a", "b"),
    outputs: bools("out"),
    params: [],
  },
  or: {
    name: "ИЛИ",
    group: "Базовые элементы",
    description: "Истина, если хотя бы один вход истинен.",
    symbol: "OR",
    shape: "box",
    inputs: bools("a", "b"),
    outputs: bools("out"),
    params: [],
  },
  not: {
    name: "НЕ",
    group: "Базовые элементы",
    description: "Инвертирует логический сигнал.",
    symbol: "NOT",
    shape: "box",
    inputs: bools("in"),
    outputs: bools("out"),
    params: [],
  },
  constant: {
    name: "Константа",
    group: "Базовые элементы",
    description: "Постоянное значение для входа другого блока.",
    symbol: "CONST",
    shape: "box",
    inputs: [],
    outputs: nums("out"),
    params: [param("value", "значение", "float", 0, { description: "Выдаваемое число." })],
  },
  compare: {
    name: "Компаратор",
    group: "Сравнение",
    description: "Сравнивает два числа выбранной операцией.",
    symbol: "a ? b",
    shape: "box",
    inputs: nums("a", "b"),
    outputs: bools("out"),
    params: [
      param("op", "операция", "int", 0, {
        choices: [
          { value: 0, label: "a = b" },
          { value: 1, label: "a ≠ b" },
          { value: 2, label: "a < b" },
          { value: 3, label: "a ≤ b" },
          { value: 4, label: "a > b" },
          { value: 5, label: "a ≥ b" },
        ],
        description: "Какое сравнение выполнить.",
      }),
    ],
  },
  add: {
    name: "Сложение",
    group: "Математика",
    description: "Сумма двух чисел.",
    symbol: "a + b",
    shape: "box",
    inputs: nums("a", "b"),
    outputs: nums("out"),
    params: [],
  },
  sub: {
    name: "Вычитание",
    group: "Математика",
    description: "Разность двух чисел.",
    symbol: "a − b",
    shape: "box",
    inputs: nums("a", "b"),
    outputs: nums("out"),
    params: [],
  },
  timer_on: {
    name: "Задержка включения",
    group: "Таймеры",
    description: "Выход становится истинным, когда вход был истинным дольше заданного времени.",
    symbol: "TON",
    shape: "box",
    inputs: bools("in"),
    outputs: bools("out"),
    params: [
      param("time", "Время", "duration", "1s", {
        description: "Сколько входу нужно быть истинным, например 5s.",
      }),
    ],
  },
  timer_off: {
    name: "Задержка выключения",
    group: "Таймеры",
    description: "Выход остаётся истинным заданное время после сброса входа.",
    symbol: "TOF",
    shape: "box",
    inputs: bools("in"),
    outputs: bools("out"),
    params: [
      param("time", "Время", "duration", "1s", {
        description: "Сколько выход держится после сброса входа.",
      }),
    ],
  },
  pulse: {
    name: "Импульс",
    group: "Таймеры",
    description: "Выдаёт импульс заданной длины по переднему фронту входа.",
    symbol: "TP",
    shape: "box",
    inputs: bools("in"),
    outputs: bools("out"),
    params: [param("time", "Длительность", "duration", "1s")],
  },
  rs_trigger: {
    name: "RS-триггер",
    group: "Триггеры",
    description: "Запоминает состояние: установка по S, сброс по R.",
    symbol: "RS",
    shape: "box",
    inputs: bools("s", "r"),
    outputs: bools("q"),
    params: [],
  },
  rising_edge: {
    name: "Передний фронт",
    group: "Триггеры",
    description: "Истина на один скан, когда вход стал истинным.",
    symbol: "↑",
    shape: "box",
    inputs: bools("in"),
    outputs: bools("out"),
    params: [],
  },
  counter: {
    name: "Счётчик",
    group: "Счётчики",
    description: "Счёт импульсов вверх и вниз со сбросом.",
    symbol: "CTUD",
    shape: "box",
    inputs: bools("up", "down", "reset"),
    outputs: [{ name: "count", ty: "int" }],
    params: [],
  },
  scale: {
    name: "Масштабирование",
    group: "Масштабирование",
    description: "Линейный пересчёт диапазона входа в диапазон выхода.",
    symbol: "SCALE",
    shape: "box",
    inputs: [{ name: "in", ty: "float" }],
    outputs: [{ name: "out", ty: "float" }],
    params: [
      param("in_min", "вход, мин", "float", 0),
      param("in_max", "вход, макс", "float", 4095),
      param("out_min", "выход, мин", "float", 0),
      param("out_max", "выход, макс", "float", 100),
      param("clamp", "ограничивать", "bool", false, {
        description: "Не выходить за диапазон выхода.",
      }),
    ],
  },
  digital_in: {
    name: "Цифровой вход",
    group: "Входы и выходы",
    description: "Чтение цифрового входа платы.",
    symbol: "DI",
    shape: "box",
    inputs: [],
    outputs: bools("out"),
    params: [
      param("pin", "вывод", "pin", 0),
      param("pullup", "подтяжка", "bool", false),
      param("inverted", "инверсия", "bool", false),
    ],
  },
  digital_out: {
    name: "Цифровой выход",
    group: "Входы и выходы",
    description: "Управление реле или светодиодом через цифровой выход платы.",
    symbol: "DO",
    shape: "box",
    inputs: bools("in", "en"),
    outputs: [],
    params: [
      param("pin", "вывод", "pin", 0),
      param("inverted", "инверсия", "bool", false),
      param("on_fault", "при аварии", "int", 0, {
        choices: [
          { value: 0, label: "выключить" },
          { value: 1, label: "включить" },
          { value: 2, label: "держать" },
        ],
      }),
    ],
  },
  analog_in: {
    name: "Аналоговый вход",
    group: "Входы и выходы",
    description: "Чтение АЦП платы, отсчёты 0…4095.",
    symbol: "AI",
    shape: "box",
    inputs: [],
    outputs: [{ name: "out", ty: "float" }],
    params: [param("pin", "вывод", "pin", 0)],
  },
  pwm_out: {
    name: "ШИМ-выход",
    group: "Входы и выходы",
    description: "Широтно-импульсный сигнал на выводе платы: вход задаёт скважность.",
    symbol: "PWM",
    shape: "box",
    inputs: [{ name: "in", ty: "int" }],
    outputs: [],
    params: [param("pin", "вывод", "pin", 0)],
  },
};

/** Kinds in the order of the library. */
const LIBRARY_ORDER = Object.keys(KINDS).filter((kind) => kind !== "uart_control");

/**
 * Tag kinds: a block with a physical pin. `short` is the tree's kind label, `ty` the type of
 * its main port, `input` whether it is an input tag (listed under Входы) or an output tag.
 */
const TAG_KINDS: Record<string, { short: string; ty: PortTy; input: boolean }> = {
  digital_in: { short: "DI", ty: "bool", input: true },
  analog_in: { short: "AI", ty: "float", input: true },
  digital_out: { short: "DO", ty: "bool", input: false },
  pwm_out: { short: "PWM", ty: "int", input: false },
};

// ---- state ----

/** A tag: a physical input or output of the project, placed on sheets by blocks. */
interface MockTag {
  id: string;
  kind: string;
  /** Values of all parameters, defaults included; shared by all copies of the tag. */
  params: Record<string, unknown>;
}

/** A variable (tag in the sense of the logic): read and written by variable blocks. */
interface MockVar {
  name: string;
  ty: string;
  init: unknown;
  description: string;
  retain: boolean;
}

interface MockBlock {
  id: string;
  kind: string;
  sheet: number;
  x: number;
  y: number;
  /** Values of all parameters, defaults included (plain blocks only). */
  params: Record<string, unknown>;
  /** Constants on inputs, as text. */
  constants: Record<string, string>;
  note: string | null;
  /** The tag this block is a copy of (tag blocks only). */
  tagId?: string;
  /** The variable this block reads or writes (variable blocks only). */
  varName?: string;
  varWrite?: boolean;
}

interface MockState {
  blocks: MockBlock[];
  /** Links as `from` / `to` pairs of the contract (`block.port`). */
  links: { from: string; to: string }[];
  tags: MockTag[];
  vars: MockVar[];
  sheets: MockSheet[];
  expanders: MockExpander[];
  arrays: ArrayVar[];
  structs: StructVar[];
  /** Network services that are on (their block ids are the kinds) and MQTT topics. */
  services: { kind: string; on: boolean }[];
  topics: { kind: "mqtt_publish" | "mqtt_subscribe"; id: string }[];
  /** Switched-on UARTs and the blocks added from the tree (kind and id), without real blocks. */
  uarts: UartConfig[];
  waiting: { kind: string; id: string; port?: number }[];
}

/** Default values of the parameters of a kind, with some overrides. */
function paramDefaults(kind: string, overrides: Record<string, unknown> = {}): Record<string, unknown> {
  const values: Record<string, unknown> = {};
  for (const p of KINDS[kind].params) values[p.name] = p.default;
  return { ...values, ...overrides };
}

/** The pump example: layout.toml coordinates, logic.toml parameters, links, tags and variables. */
function pumpState(): MockState {
  const block = (
    id: string,
    kind: string,
    x: number,
    y: number,
    overrides: Record<string, unknown> = {},
    constants: Record<string, string> = {},
  ): MockBlock => ({
    id,
    kind,
    sheet: 1,
    x,
    y,
    params: paramDefaults(kind, overrides),
    constants,
    note: null,
  });
  // A tag block: its id is the tag id, its parameters live in the tag.
  const tagBlock = (tag: string, kind: string, x: number, y: number): MockBlock => ({
    id: tag,
    kind,
    sheet: 1,
    x,
    y,
    params: {},
    constants: {},
    note: null,
    tagId: tag,
  });
  return {
    blocks: [
      tagBlock("sensor", "analog_in", 40, 80),
      block("pressure", "scale", 220, 80, { in_max: 4095, out_max: 10 }),
      block("low", "compare", 400, 80, { op: 2 }, { b: "2.0" }),
      block("delay", "timer_on", 580, 80, { time: "5s" }),
      tagBlock("pump", "digital_out", 760, 80),
      // A variable read on sheet 2: the pressure limit is used, pump_on is not.
      {
        id: "get_pressure_limit",
        kind: "var_get",
        sheet: 2,
        x: 120,
        y: 120,
        params: {},
        constants: {},
        note: null,
        varName: "pressure_limit",
        varWrite: false,
      },
    ],
    links: [
      { from: "sensor.out", to: "pressure.in" },
      { from: "pressure.out", to: "low.a" },
      { from: "low.out", to: "delay.in" },
      { from: "delay.out", to: "pump.in" },
    ],
    tags: [
      // Not placed on any sheet: the tree shows it with an orange mark.
      { id: "level_low", kind: "digital_in", params: paramDefaults("digital_in", { pin: 4 }) },
      { id: "sensor", kind: "analog_in", params: paramDefaults("analog_in", { pin: 34 }) },
      { id: "pump", kind: "digital_out", params: paramDefaults("digital_out", { pin: 26 }) },
    ],
    vars: [
      { name: "pump_on", ty: "bool", init: false, description: "Насос включён", retain: false },
      {
        name: "pressure_limit",
        ty: "float",
        init: 2.5,
        description: "Порог давления, бар",
        retain: true,
      },
    ],
    sheets: SHEETS.map((x) => ({ ...x })),
    expanders: [],
    arrays: [],
    structs: [],
    services: [],
    topics: [],
    uarts: [],
    waiting: [],
  };
}

let state: MockState = pumpState();
let history: MockState[] = [];
let future: MockState[] = [];

/** Puts the mock back to the pump example and forgets the history. */
export function resetMockLogic(): void {
  state = pumpState();
  history = [];
  future = [];
}

/**
 * Benchmark: `n` logic blocks (and / or / not, cycled) on sheet 1 in a 10-column grid, each
 * bool output chained into the next block's first input. Replaces the logic and forgets history.
 */
export function mockBench(n: number): void {
  const kinds = ["and", "or", "not"];
  const blocks: MockBlock[] = [];
  const links: { from: string; to: string }[] = [];
  for (let i = 1; i <= n; i += 1) {
    const kind = kinds[(i - 1) % kinds.length];
    const col = (i - 1) % 10;
    const row = Math.floor((i - 1) / 10);
    blocks.push({
      id: `b${i}`,
      kind,
      sheet: 1,
      x: 40 + col * 180,
      y: 80 + row * 100,
      params: paramDefaults(kind),
      constants: {},
      note: null,
    });
    if (i > 1) {
      const port = kind === "not" ? "in" : "a";
      links.push({ from: `b${i - 1}.out`, to: `b${i}.${port}` });
    }
  }
  const base = pumpState();
  state = { ...base, blocks, links, tags: [], vars: [] };
  history = [];
  future = [];
}

export function mockCanUndo(): boolean {
  return history.length > 0;
}

export function mockCanRedo(): boolean {
  return future.length > 0;
}

export function mockUndo(): boolean {
  const prev = history.pop();
  if (!prev) return false;
  future.push(structuredClone(state));
  state = prev;
  return true;
}

export function mockRedo(): boolean {
  const next = future.pop();
  if (!next) return false;
  history.push(structuredClone(state));
  state = next;
  return true;
}

/** Runs an edit on the state: one undo step on success, the old state is kept on error. */
function mutate<T>(fn: (s: MockState) => T): T {
  const before = structuredClone(state);
  try {
    const result = fn(state);
    history.push(before);
    if (history.length > 200) history.shift();
    future = [];
    return result;
  } catch (e) {
    state = before;
    throw e;
  }
}

// ---- lookups ----

function tagOf(s: MockState, id: string): MockTag | undefined {
  return s.tags.find((t) => t.id === id);
}

/** Definition of a block: its kind, or the variable it reads or writes. */
function defOf(s: MockState, b: MockBlock): KindDef {
  if (b.varName !== undefined) {
    const v = s.vars.find((x) => x.name === b.varName);
    const ty = v ? variablePortTy(v.ty) : "any";
    const write = b.varWrite === true;
    return {
      name: write ? "Запись переменной" : "Чтение переменной",
      group: "Переменные",
      description: `Переменная «${b.varName}».`,
      symbol: b.varName,
      shape: write ? "set" : "get",
      inputs: write ? [{ name: "in", ty }] : [],
      outputs: write ? [] : [{ name: "out", ty }],
      params: [],
    };
  }
  return KINDS[b.kind];
}

/** Parameter values of a block: a tag's block shares the values of its tag. */
function paramsOf(s: MockState, b: MockBlock): Record<string, unknown> {
  if (b.tagId !== undefined) return tagOf(s, b.tagId)?.params ?? {};
  return b.params;
}

/** Type of the port named by `block.port`, or undefined when there is no such port. */
function portType(ref: string, side: "out" | "in", s: MockState): PortTy | undefined {
  const [id, port] = splitRef(ref);
  const b = s.blocks.find((x) => x.id === id);
  if (!b) return undefined;
  const def = defOf(s, b);
  const defs = side === "out" ? def.outputs : def.inputs;
  return defs.find((p) => p.name === port)?.ty;
}

function blockOf(s: MockState, id: string): MockBlock {
  const b = s.blocks.find((x) => x.id === id);
  if (!b) throw new Error(`Блок «${id}» не найден`);
  return b;
}

/** Id `base` if it is free, otherwise `base_2`, `base_3`… (free among blocks and tags). */
function freeId(s: MockState, base: string): string {
  const taken = (id: string) => s.blocks.some((b) => b.id === id) || s.tags.some((t) => t.id === id);
  if (!taken(base)) return base;
  for (let n = 2; ; n += 1) {
    const id = `${base}_${n}`;
    if (!taken(id)) return id;
  }
}

/** Removes blocks by id, with the links that touch them. */
function removeBlocks(s: MockState, ids: string[]): void {
  const gone = new Set(ids);
  s.blocks = s.blocks.filter((b) => !gone.has(b.id));
  s.links = s.links.filter((l) => !gone.has(splitRef(l.from)[0]) && !gone.has(splitRef(l.to)[0]));
}

// ---- geometry ----

/** Width of a text of `size` points: about 0.58 em per character, as in the editor. */
function textWidth(text: string, size: number): number {
  return [...text].length * 0.58 * size;
}

function longest(labels: string[], size: number): number {
  return labels.reduce((max, label) => Math.max(max, textWidth(label, size)), 0);
}

/** Size of a block: boxes by their ports, get/set tags by their name; multiples of the grid. */
export function blockSize(
  label: string,
  inputs: ViewPort[],
  outputs: ViewPort[],
  shape: ViewShape,
): { w: number; h: number } {
  if (shape !== "box") {
    const en = shape === "set" && inputs.length > 1;
    const icons = shape === "set" ? 28 : 16;
    const w = Math.ceil((textWidth(label, 12) + (en ? 32 : 12) + icons) / GRID) * GRID;
    return { w: Math.max(w, 50), h: en ? TAG_H * 2 : TAG_H };
  }
  const rows = Math.max(inputs.length, outputs.length, 1);
  const portsW =
    longest(
      inputs.map((p) => p.label),
      9.5,
    ) +
    longest(
      outputs.map((p) => p.label),
      9.5,
    ) +
    22;
  const raw = Math.max(textWidth(label, 11) + 16, portsW, 64);
  return {
    w: Math.ceil(raw / GRID) * GRID,
    h: HEAD_H + rows * ROW_H + 10,
  };
}

// ---- view ----

function isGeneric(ty: PortTy): boolean {
  return ty === "any" || ty === "number" || ty === "same";
}

/** Type of a link: the source output, or the input when the output is generic; `any` otherwise. */
export function linkType(srcTy: PortTy, dstTy: PortTy): PortTy {
  if (!isGeneric(srcTy)) return srcTy;
  if (!isGeneric(dstTy)) return dstTy;
  return "any";
}

function splitRef(ref: string): [string, string] {
  const dot = ref.indexOf(".");
  return dot < 0 ? [ref, ""] : [ref.slice(0, dot), ref.slice(dot + 1)];
}

function viewBlock(s: MockState, b: MockBlock): ViewBlock {
  const def = defOf(s, b);
  const inputs: ViewPort[] = def.inputs.map((p) => ({
    name: p.name,
    label: p.name,
    ty: p.ty,
    inverted: false,
    value: b.constants[p.name] ?? null,
  }));
  const outputs: ViewPort[] = def.outputs.map((p) => ({
    name: p.name,
    label: p.name,
    ty: p.ty,
    inverted: false,
  }));
  const size = blockSize(def.symbol, inputs, outputs, def.shape);
  const note = b.tagId !== undefined ? `GPIO${tagOf(s, b.tagId)?.params.pin ?? "?"}` : b.note;
  return {
    id: b.id,
    kind: b.kind,
    label: def.symbol,
    group: def.group,
    shape: def.shape,
    sheet: b.sheet,
    x: b.x,
    y: b.y,
    w: size.w,
    h: size.h,
    inputs,
    outputs,
    note,
    tag: b.tagId ?? null,
  };
}

/** The logic of the mock, in the shape of the contract's `logic_view`. */
export function mockLogicView(): LogicView {
  const links: ViewLink[] = [];
  for (const l of state.links) {
    const src = portType(l.from, "out", state);
    const dst = portType(l.to, "in", state);
    if (src === undefined || dst === undefined) continue;
    links.push({ from: l.from, to: l.to, ty: linkType(src, dst) });
  }
  return {
    sheets: sheetList(state),
    // The mock has no check: the scan goes in the order of the blocks (specs/canvas-rules).
    blocks: state.blocks.map((b, i) => ({ ...viewBlock(state, b), order: i + 1 })),
    links,
  };
}

/**
 * Properties of one block, with the current parameter values. An id that is not on any
 * sheet but names a tag gives the tag's properties (the tree asks for unplaced tags too).
 */
export function mockBlockInfo(id: string): BlockInfo {
  const s = state;
  const b = s.blocks.find((x) => x.id === id);
  const tag = b ? undefined : tagOf(s, id);
  if (!b && !tag) throw new Error(`Блок «${id}» не найден`);
  const kind = b ? b.kind : (tag?.kind ?? "");
  const def = b ? defOf(s, b) : KINDS[kind];
  const values = b ? paramsOf(s, b) : (tag?.params ?? {});
  return {
    id,
    kind,
    name: def.name,
    description: def.description,
    params: def.params.map((p) => ({ ...p, value: values[p.name] ?? p.default })),
    docs: MOCK_DOCS[kind] ?? null,
  };
}

/** Help of a few kinds, so the help column can be seen without the app. */
const MOCK_DOCS: Record<string, string> = {
  timer_on: [
    "# Задержка включения (TON)",
    "",
    "Выход **out** становится истинным, когда вход **in** истинен дольше времени **time**.",
    "Когда вход ложен, выход сразу ложен и отсчёт начинается заново.",
    "",
    "| Порт | Тип | Назначение |",
    "|---|---|---|",
    "| in | bool | запуск отсчёта |",
    "| out | bool | истина после задержки |",
  ].join("\n"),
};

/** The library of the mock: every kind that can be added. */
export function mockLibrary(): LibraryItem[] {
  return LIBRARY_ORDER.map((type) => ({
    type,
    name: KINDS[type].name,
    group: KINDS[type].group,
    description: KINDS[type].description,
  }));
}

/**
 * The project tree of the mock: tags with `placed` and their main-port type, variables with
 * `used`, `init` and `retain`.
 */
function freeReadPorts(s: MockState): number[] {
  return [...s.uarts.map((u) => u.number).filter((port) => port === 1 || port === 2).sort(), -1]
    .filter((port) => !s.waiting.some((w) => w.kind === "uart_read" && (w.port ?? -1) === port));
}

/** UART, Modbus, radio and displays of the mock project. */
function mockBuses(s: MockState): Pick<Tree, "uart" | "modbus" | "radio" | "displays"> {
  const rows = (kind: string) =>
    s.waiting.filter((w) => w.kind === kind).map((w) => ({ id: w.id, caption: w.id, ty: "", placed: false }));
  const group = (kind: string, caption: string, hint = "") => ({
    kind,
    caption,
    hint,
    can_add: rows(kind).length === 0,
    blocks: rows(kind).map((row) => ({ row, devices: kind.endsWith("_master") ? [] : null, full: false, tags: [] })),
  });
  return {
    uart: {
      ports: [1, 2].map((number) => ({
        number,
        config: s.uarts.find((u) => u.number === number) ?? null,
        pullable: s.uarts.some((u) => u.number === number),
        control: s.blocks.find((b) => b.kind === "uart_control" && b.params.port === number)?.id ?? null,
        block: null,
        users: [],
        missing: false,
      })),
      reads: rows("uart_read"),
      sends: rows("uart_send"),
      can_add_read: freeReadPorts(s).length > 0,
      read_ports: freeReadPorts(s),
    },
    modbus: [
      group("modbus_rtu_master", "+ RTU Master"),
      group("modbus_rtu_slave", "+ RTU Slave"),
      group("modbus_tcp_master", "+ TCP Master"),
      group("modbus_tcp_slave", "+ TCP Slave"),
    ],
    radio: [group("lora_e220", "+ Модем"), group("lora_point", "+ Slave"), group("lora_centre", "+ Master")],
    displays: [
      { kind: "oled", caption: "+ OLED", displays: rows("oled").map((row) => ({ row, menu: false })) },
      { kind: "lcd", caption: "+ LCD", displays: rows("lcd").map((row) => ({ row, menu: false })) },
    ],
  };
}

/** «Сеть» of the mock project: the services are kept by kind, without real blocks. */
function mockNetwork(s: MockState): Tree["network"] {
  const has = (kind: string) => s.services.some((x) => x.kind === kind);
  const kinds: [string, string][] = [
    ["wifi", "Wi-Fi"],
    ["ethernet", "Ethernet"],
  ];
  if (has("wifi") || has("ethernet")) kinds.push(["web_ui", "Веб-интерфейс"], ["mqtt", "MQTT"]);
  return {
    modbus_enabled: s.services.find((x) => x.kind === "modbus")?.on ?? s.waiting.some((x) => /modbus_(rtu|tcp)_/.test(x.kind)),
    services: kinds.map(([kind, title]) => {
      const service = s.services.find((x) => x.kind === kind);
      return {
        kind,
        title,
        id: service ? kind : null,
        on: service?.on ?? false,
        placed: false,
        pullable: kind !== "web_ui",
      };
    }),
    topics: has("mqtt") ? s.topics.map((t) => ({ ...t, topic: "", placed: false })) : [],
    pages: has("web_ui") ? [{ name: "Главная", widgets: [] }] : [],
  };
}

export function mockProjectTree(): Tree {
  const s = state;
  const placed = (tagId: string) => s.blocks.some((b) => b.tagId === tagId);
  const points = (input: boolean): IoPoint[] =>
    s.tags
      .filter((t) => TAG_KINDS[t.kind].input === input)
      .map((t) => ({
        id: t.id,
        kind: TAG_KINDS[t.kind].short,
        pin: Number(t.params.pin) < 0 ? "не подключён" : `GPIO${t.params.pin}`,
        wired: Number(t.params.pin) >= 0,
        placed: placed(t.id),
        ty: TAG_KINDS[t.kind].ty,
      }));
  return {
    name: "pump",
    i2c: { set: false, sda: -1, scl: -1, users: [], pins: [] },
    board: "esp32:esp32:esp32",
    board_name: "ESP32 DevKit",
    sheets: sheetList(s),
    expanders: s.expanders.map((e) => ({ ...e, taken: 0 })),
    project_blocks: [],
    arrays: s.arrays.map((x) => ({ ...x, used: false })),
    structs: s.structs.map((x) => ({ ...x, placed: false })),
    network: mockNetwork(s),
    ...mockBuses(s),
    inputs: points(true),
    outputs: points(false),
    variables: s.vars.map((v) => ({
      name: v.name,
      ty: v.ty,
      description: v.description,
      used: s.blocks.some((b) => b.varName === v.name),
      init: v.init,
      retain: v.retain,
    })),
    panel_devices: [],
  };
}

// ---- commands ----

const MUTATING = new Set([
  "move_block",
  "connect",
  "disconnect",
  "remove_block",
  "add_block",
  "set_params",
  "delete_from_sheet",
  "place_on_sheet",
  "remove_tag",
  "set_variable",
  "remove_variable",
  "add_variable_block",
  "set_var_write_enable",
  "sheet_edit",
  "set_expander",
  "data_edit",
  "service_edit",
  "bus_edit",
  "remove_expander",
]);

function str(args: Record<string, unknown>, key: string): string {
  const v = args[key];
  if (typeof v !== "string") throw new Error(`Нужен текст «${key}»`);
  return v;
}

function num(args: Record<string, unknown>, key: string): number {
  const v = args[key];
  if (typeof v !== "number" || !Number.isFinite(v)) throw new Error(`Нужно число «${key}»`);
  return v;
}

/** A number argument that may be omitted. */
function optNum(args: Record<string, unknown>, key: string, fallback: number): number {
  const v = args[key];
  return typeof v === "number" && Number.isFinite(v) ? v : fallback;
}

/** Parameter values and kind that `set_params` writes to: a block, a tag block, or a tag. */
function paramStore(s: MockState, id: string): { kind: string; values: Record<string, unknown> } {
  const b = s.blocks.find((x) => x.id === id);
  if (b) {
    if (b.varName !== undefined) throw new Error(`У блока «${id}» нет параметров`);
    if (b.tagId !== undefined) {
      const tag = tagOf(s, b.tagId);
      if (tag) return { kind: tag.kind, values: tag.params };
    }
    return { kind: b.kind, values: b.params };
  }
  const tag = tagOf(s, id);
  if (tag) return { kind: tag.kind, values: tag.params };
  throw new Error(`Блок «${id}» не найден`);
}

/** Checks a variable name using the same rule as the editor. */
function checkVarName(name: string): void {
  if (!isVariableName(name)) {
    throw new Error("Имя переменной не должно быть пустым, с пробелами по краям или с управляющими символами");
  }
}

/**
 * Runs one command of the shared command set on the mock.
 * `changed` tells whether the logic was edited (undo step, dirty mark).
 */
export function mockCommand(name: string, args: unknown): { result: unknown; changed: boolean } {
  const a = (args ?? {}) as Record<string, unknown>;
  if (name === "list_block_types") return { result: mockLibrary(), changed: false };
  if (!MUTATING.has(name)) throw new Error(`Неизвестная команда: ${name}`);

  const result = mutate((s) => {
    switch (name) {
      case "sheet_edit": {
        // The same rules as crab-core: an entry with nothing set goes away, a swap moves the blocks.
        const action = str(a, "action");
        if (action === "set_info") {
          const info: MockSheet = {
            number: num(a, "number"),
            name: str(a, "name").trim(),
            comment: str(a, "comment").trim(),
            background: a.background === true,
            disabled: a.disabled === true,
          };
          s.sheets = s.sheets.filter((x) => x.number !== info.number);
          if (info.name || info.comment || info.background || info.disabled) s.sheets.push(info);
          s.sheets.sort((x, y) => x.number - y.number);
        } else if (action === "swap") {
          const [x, y] = [num(a, "a"), num(a, "b")];
          const swap = (n: number) => (n === x ? y : n === y ? x : n);
          for (const b of s.blocks) b.sheet = swap(b.sheet);
          for (const sh of s.sheets) sh.number = swap(sh.number);
          s.sheets.sort((p, q) => p.number - q.number);
        } else if (action === "delete") {
          const n = num(a, "number");
          const gone = new Set(s.blocks.filter((b) => b.sheet === n).map((b) => b.id));
          s.blocks = s.blocks.filter((b) => !gone.has(b.id));
          s.links = s.links.filter((l) => !gone.has(l.from.split(".")[0]) && !gone.has(l.to.split(".")[0]));
          s.sheets = s.sheets.filter((x) => x.number !== n);
        } else {
          throw new Error(`Неизвестное действие с листом: ${action}`);
        }
        return null;
      }
      case "move_block": {
        const b = blockOf(s, str(a, "id"));
        b.x = num(a, "x");
        b.y = num(a, "y");
        b.sheet = num(a, "sheet");
        return null;
      }
      case "connect": {
        const from = str(a, "from");
        const to = str(a, "to");
        const src = portType(from, "out", s);
        const dst = portType(to, "in", s);
        if (src === undefined) throw new Error(`Нет выхода «${from}»`);
        if (dst === undefined) throw new Error(`Нет входа «${to}»`);
        if (!isGeneric(src) && !isGeneric(dst) && src !== dst) {
          throw new Error(`Несовместимые типы: ${src} и ${dst}`);
        }
        const [toId, toPort] = splitRef(to);
        const target = blockOf(s, toId);
        // A link replaces the constant of the input and any link already there.
        delete target.constants[toPort];
        s.links = s.links.filter((l) => l.to !== to).concat({ from, to });
        return null;
      }
      case "disconnect": {
        const to = str(a, "to");
        if (!s.links.some((l) => l.to === to)) throw new Error(`Связи в «${to}» нет`);
        s.links = s.links.filter((l) => l.to !== to);
        return null;
      }
      case "remove_block": {
        const id = str(a, "id");
        blockOf(s, id);
        removeBlocks(s, [id]);
        return null;
      }
      case "delete_from_sheet": {
        // The tag itself stays in the project (only its block leaves the sheet); copies go.
        const id = str(a, "id");
        blockOf(s, id);
        removeBlocks(s, [id]);
        return null;
      }
      case "place_on_sheet": {
        const id = str(a, "id");
        const sheet = num(a, "sheet");
        const x = num(a, "x");
        const y = num(a, "y");
        const tag = tagOf(s, id);
        if (!tag) throw new Error(`Тег «${id}» не найден`);
        const copies = s.blocks.filter((b) => b.tagId === id);
        const onSheet = copies.some((b) => b.sheet === sheet);
        if (copies.length === 0 || onSheet) {
          // Not placed yet: the block takes the tag's id; already on this sheet: a copy.
          const newId = copies.length === 0 ? id : freeId(s, id);
          s.blocks.push({
            id: newId,
            kind: tag.kind,
            sheet,
            x,
            y,
            params: {},
            constants: {},
            note: null,
            tagId: id,
          });
          return { id: newId };
        }
        // Placed on another sheet: the first block moves here.
        const first = copies[0];
        first.sheet = sheet;
        first.x = x;
        first.y = y;
        return { id: first.id };
      }
      case "remove_tag": {
        const id = str(a, "id");
        if (!tagOf(s, id)) throw new Error(`Тег «${id}» не найден`);
        removeBlocks(
          s,
          s.blocks.filter((b) => b.tagId === id).map((b) => b.id),
        );
        s.tags = s.tags.filter((t) => t.id !== id);
        return null;
      }
      case "add_block": {
        const type = str(a, "type");
        const def = KINDS[type];
        if (!def) throw new Error(`Неизвестный тип блока: ${type}`);
        const id = freeId(s, type);
        if (TAG_KINDS[type]) {
          // A tag kind adds a tag and its block on the sheet.
          s.tags.push({ id, kind: type, params: paramDefaults(type) });
          s.blocks.push({
            id,
            kind: type,
            sheet: optNum(a, "sheet", 1),
            // Without a point the backend picks a free place; the mock puts it at the top left.
            x: optNum(a, "x", 40),
            y: optNum(a, "y", 40),
            params: {},
            constants: {},
            note: null,
            tagId: id,
          });
          return id;
        }
        s.blocks.push({
          id,
          kind: type,
          sheet: optNum(a, "sheet", 1),
          // Without a point (a double click in the library) the backend picks a free place.
          x: optNum(a, "x", 40),
          y: optNum(a, "y", 40),
          params: paramDefaults(type),
          constants: {},
          note: null,
        });
        return id;
      }
      case "set_params": {
        const id = str(a, "id");
        const store = paramStore(s, id);
        const values = (a.params ?? {}) as Record<string, unknown>;
        const def = KINDS[store.kind];
        for (const [key, value] of Object.entries(values)) {
          if (!def.params.some((p) => p.name === key)) {
            throw new Error(`У блока «${id}» нет параметра «${key}»`);
          }
          store.values[key] = value;
        }
        return null;
      }
      case "set_variable": {
        const name = str(a, "name");
        const type = str(a, "type");
        if (!VARIABLE_TYPES.includes(type)) {
          throw new Error(`type: тип переменной (${VARIABLE_TYPES.slice(0, 8).join(", ")}…)`);
        }
        const newName = typeof a.rename_to === "string" ? a.rename_to : name;
        checkVarName(newName);
        const init = a.init === undefined ? null : a.init;
        const description = typeof a.description === "string" ? a.description : "";
        const old = s.vars.find((v) => v.name === name);
        if (!old) {
          if (s.vars.some((v) => v.name === newName)) {
            throw new Error(`Переменная «${newName}» уже есть`);
          }
          s.vars.push({
            name: newName,
            ty: type,
            init,
            description,
            retain: a.retain === true,
          });
          return null;
        }
        if (newName !== name && s.vars.some((v) => v.name === newName)) {
          throw new Error(`Переменная «${newName}» уже есть`);
        }
        old.name = newName;
        old.ty = type;
        old.init = init;
        old.description = description;
        if (typeof a.retain === "boolean") old.retain = a.retain;
        for (const b of s.blocks) {
          if (b.varName === name) b.varName = newName;
        }
        return null;
      }
      case "bus_edit": {
        const action = str(a, "action");
        if (action === "uart_toggle") {
          const n = num(a, "number");
          s.uarts = s.uarts.filter((u) => u.number !== n);
          if (a.on === true) {
            s.uarts.push({
              number: n,
              speed: 9600,
              format: "8N1",
              rx: n === 2 ? 16 : -1,
              tx: n === 2 ? 17 : -1,
              de: -1,
              rx_buffer: 256,
            });
          }
        } else if (action === "uart_read_add") {
          const port = num(a, "port");
          if (!freeReadPorts(s).includes(port)) throw new Error("Порт для чтения недоступен или уже занят");
          const id = "uart_read_" + (port === -1 ? "usb" : port);
          s.waiting.push({ kind: "uart_read", id, port });
        } else if (action === "uart_place") {
          const number = num(a, "number");
          if ((number !== 1 && number !== 2) || !s.uarts.some((u) => u.number === number)) {
            throw new Error("Порт UART не включён");
          }
          const pos = { sheet: num(a, "sheet"), x: num(a, "x"), y: num(a, "y") };
          const existing = s.blocks.find((b) => b.kind === "uart_control" && b.params.port === number);
          if (existing) Object.assign(existing, pos);
          else s.blocks.push({
            id: freeId(s, "uart_control"), kind: "uart_control", ...pos,
            params: paramDefaults("uart_control", { port: number }), constants: {}, note: null,
          });
        } else if (action === "uart_set") {
          const config = a.config as UartConfig;
          s.uarts = s.uarts.map((u) => (u.number === config.number ? config : u));
        } else if (action === "add") {
          const kind = str(a, "kind");
          const n = s.waiting.filter((w) => w.kind === kind).length + 1;
          s.waiting.push({ kind, id: `${kind}${n}` });
        } else if (action === "remove") {
          s.waiting = s.waiting.filter((w) => w.id !== str(a, "id"));
        } else {
          throw new Error("Устройства, теги и меню — только в приложении");
        }
        return null;
      }
      case "service_edit": {
        const action = str(a, "action");
        const kind = str(a, "kind");
        if (action === "add_topic") {
          const n = s.topics.filter((t) => t.kind === kind).length + 1;
          s.topics.push({ kind: kind as "mqtt_publish" | "mqtt_subscribe", id: `${kind}${n}` });
          return null;
        }
        const on = a.on === true;
        const service = s.services.find((x) => x.kind === kind);
        if (kind === "modbus") {
          if (service) service.on = on;
          else s.services.push({ kind, on });
        } else if (kind === "web_ui" && service) service.on = on;
        else if (on && !service) s.services.push({ kind, on: true });
        else if (!on) s.services = s.services.filter((x) => x.kind !== kind);
        return null;
      }
      case "data_edit": {
        // Arrays and structures by name; blocks of structures are only in the application.
        const action = str(a, "action");
        const own = <T extends { name: string }>(list: T[], item: T, old: unknown): T[] => {
          if (!item.name) throw new Error("Укажите имя");
          const clash = list.some((x) => x.name === item.name && x.name !== old);
          if (clash) throw new Error(`Имя «${item.name}» уже занято`);
          if (typeof old === "string") {
            if (!list.some((x) => x.name === old)) throw new Error(`«${old}» нет`);
            return list.map((x) => (x.name === old ? item : x));
          }
          return [...list, item];
        };
        if (action === "set_array") s.arrays = own(s.arrays, a.array as ArrayVar, a.old);
        else if (action === "remove_array") s.arrays = s.arrays.filter((x) => x.name !== str(a, "name"));
        else if (action === "set_struct") s.structs = own(s.structs, a.structure as StructVar, a.old);
        else if (action === "remove_struct") s.structs = s.structs.filter((x) => x.name !== str(a, "name"));
        else throw new Error("Блоки структур — только в приложении");
        return null;
      }
      case "set_expander": {
        const id = str(a, "id");
        const old = s.expanders.find((e) => e.id === id);
        const chip = typeof a.chip === "string" ? a.chip : (old?.chip ?? "pcf8574");
        const info = EXPANDER_CHIPS[chip];
        if (!info) throw new Error("chip: pcf8574, pcf8574a или pcf8575");
        const address =
          typeof a.address === "number"
            ? a.address
            : old && info.addresses.includes(old.address)
              ? old.address
              : info.addresses[0];
        if (!info.addresses.includes(address)) throw new Error(`Адрес ${address} не подходит для ${info.name}`);
        const rename = old && typeof a.rename_to === "string" ? a.rename_to : id;
        if (rename !== id && s.expanders.some((e) => e.id === rename)) throw new Error(`Имя «${rename}» уже занято`);
        const next: MockExpander = {
          id: rename,
          chip,
          chip_name: info.name,
          address,
          sda: typeof a.sda === "number" ? a.sda : (old?.sda ?? -1),
          scl: typeof a.scl === "number" ? a.scl : (old?.scl ?? -1),
          period: typeof a.period === "string" ? a.period : (old?.period ?? "20ms"),
          pins: info.pins,
        };
        s.expanders = old ? s.expanders.map((e) => (e.id === id ? next : e)) : [...s.expanders, next];
        return null;
      }
      case "remove_expander": {
        const id = str(a, "id");
        if (!s.expanders.some((e) => e.id === id)) throw new Error(`Расширителя «${id}» нет`);
        s.expanders = s.expanders.filter((e) => e.id !== id);
        return null;
      }
      case "remove_variable": {
        const name = str(a, "name");
        if (!s.vars.some((v) => v.name === name)) throw new Error(`Переменной «${name}» нет`);
        removeBlocks(
          s,
          s.blocks.filter((b) => b.varName === name).map((b) => b.id),
        );
        s.vars = s.vars.filter((v) => v.name !== name);
        return null;
      }
      case "add_variable_block": {
        const v = str(a, "var");
        if (!s.vars.some((x) => x.name === v)) throw new Error(`Переменной «${v}» нет`);
        const write = a.write === true;
        const id = freeId(s, `${write ? "set" : "get"}_${v}`);
        s.blocks.push({
          id,
          kind: write ? "var_set" : "var_get",
          sheet: optNum(a, "sheet", 1),
          x: optNum(a, "x", 40),
          y: optNum(a, "y", 40),
          params: {},
          constants: {},
          note: null,
          varName: v,
          varWrite: write,
        });
        return { id };
      }
      case "set_var_write_enable": {
        const id = str(a, "block");
        const block = s.blocks.find((x) => x.id === id);
        if (!block?.varName) throw new Error(`Нет блока переменной «${id}»`);
        const params = { ...block.params };
        if (a.on === true) {
          block.kind = "var_set";
          block.varWrite = true;
          params.write_enable = true;
        } else {
          delete params.write_enable;
        }
        block.params = params;
        return null;
      }
      default:
        throw new Error(`Неизвестная команда: ${name}`);
    }
  });
  return { result, changed: true };
}
