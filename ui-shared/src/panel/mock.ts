// Mock panel document for plain-browser runs: A3, three sheets, symbols and wires.
// The mock keeps its own state, so the palette drop, moves, deletes and property edits
// work in the browser too. Coordinates follow crab_schematic (quarter millimetres, y down).
// Text width is about 0.5 × size per character, as in the contract.

import type {
  PageSize,
  PaletteGroup,
  PanelDropArgs,
  PanelHit,
  PanelLayoutEdit,
  PanelSheet,
  PanelSheetInfo,
  PanelSheets,
  SheetItem,
  SheetItemKind,
  SheetOp,
  TextAlign,
} from "../api";

const INK = "#202020";
const PROJECT_NAME = "Насос";
const MOCK_PAGE: PageSize = { w: 1680, h: 1184 };

const SHEETS: PanelSheetInfo[] = [
  { index: 0, title: "Титульный лист", kind: "title", sheet_id: null },
  { index: 1, title: "Силовая схема", kind: "power", id: "P1", sheet_id: "power:0" },
  { index: 2, title: "Схема управления", kind: "control", id: "C1", sheet_id: "control:0" },
];

function line(points: [number, number][], width = 2, dashed = false): SheetOp {
  return { op: "line", points, width, dashed, rgb: INK };
}

function rect(x: number, y: number, w: number, h: number, width = 2): SheetOp {
  return { op: "rect", x, y, w, h, width, rgb: INK };
}

function circle(x: number, y: number, r: number, width = 2): SheetOp {
  return { op: "circle", x, y, r, width, rgb: INK };
}

function text(
  x: number,
  y: number,
  value: string,
  size = 14,
  align: TextAlign = "left",
  bold = false,
  turn = 0,
): SheetOp {
  return { op: "text", x, y, text: value, size, align, bold, turn, rgb: INK };
}

/** Width of a text line on the sheet, by the contract's estimate. */
function textWidth(value: string, size: number): number {
  return value.length * 0.5 * size;
}

/** Bounding box of drawing ops: x, y, width, height. */
export function opsBox(ops: SheetOp[]): [number, number, number, number] {
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  const add = (x: number, y: number) => {
    x0 = Math.min(x0, x);
    y0 = Math.min(y0, y);
    x1 = Math.max(x1, x);
    y1 = Math.max(y1, y);
  };
  for (const op of ops) {
    switch (op.op) {
      case "line": {
        const pad = op.width / 2;
        for (const [x, y] of op.points) {
          add(x - pad, y - pad);
          add(x + pad, y + pad);
        }
        break;
      }
      case "rect": {
        const pad = op.width / 2;
        add(op.x - pad, op.y - pad);
        add(op.x + op.w + pad, op.y + op.h + pad);
        break;
      }
      case "circle": {
        const pad = op.width / 2;
        add(op.x - op.r - pad, op.y - op.r - pad);
        add(op.x + op.r + pad, op.y + op.r + pad);
        break;
      }
      case "dot":
        add(op.x - op.r, op.y - op.r);
        add(op.x + op.r, op.y + op.r);
        break;
      case "text": {
        const len = textWidth(op.text, op.size);
        const half = op.size / 2;
        // Quarter turns counter-clockwise: 1 runs up from y, 2 runs left from x, 3 runs down from y.
        // The run from the anchor: `a` to `b` (as hit.rs op_bounds in crab-schematic).
        const turn = ((op.turn % 4) + 4) % 4;
        const [a, b] = { left: [0, len], center: [-len / 2, len / 2], right: [-len, 0] }[op.align];
        if (turn === 1) {
          // x is the middle line; the line runs up from y.
          add(op.x - half, op.y - b);
          add(op.x + half, op.y - a);
        } else if (turn === 3) {
          add(op.x - half, op.y + a);
          add(op.x + half, op.y + b);
        } else if (turn === 2) {
          add(op.x - b, op.y - half);
          add(op.x - a, op.y + half);
        } else {
          add(op.x + a, op.y - half);
          add(op.x + b, op.y + half);
        }
        break;
      }
    }
  }
  return [x0, y0, x1 - x0, y1 - y0];
}

/** Frame, title block and sheet number, drawn on every sheet. */
function frameOps(page: PageSize, sheetTitle: string, number: number): SheetOp[] {
  const right = page.w - 20;
  const bottom = page.h - 20;
  const tbW = 520;
  const tbH = 120;
  const tx = right - tbW;
  const ty = bottom - tbH;
  return [
    rect(20, 20, page.w - 40, page.h - 40, 2),
    rect(80, 20, right - 80, bottom - 20, 1),
    rect(tx, ty, tbW, tbH, 1.5),
    line([[tx, ty + 40], [right, ty + 40]], 1),
    line([[tx + 260, ty + 40], [tx + 260, bottom]], 1),
    line([[tx + 260, ty + 80], [right, ty + 80]], 1),
    text(tx + 10, ty + 20, PROJECT_NAME, 20, "left", true),
    text(tx + 10, ty + 60, sheetTitle, 14),
    text(tx + 270, ty + 60, `Лист ${number + 1} из ${SHEETS.length}`, 12),
  ];
}

/** Moves a drawing op by a shift in page units. */
function shiftOp(op: SheetOp, dx: number, dy: number): SheetOp {
  if (dx === 0 && dy === 0) return op;
  if (op.op === "line") {
    return { ...op, points: op.points.map(([x, y]): [number, number] => [x + dx, y + dy]) };
  }
  return { ...op, x: op.x + dx, y: op.y + dy };
}

/** A symbol drawn around its centre: a terminal above, a terminal below, the body, the label. */
function symbolOps(x: number, y: number, label: string): SheetOp[] {
  const ops: SheetOp[] = [
    line([[x, y - 40], [x, y - 20]]),
    rect(x - 15, y - 20, 30, 40),
    line([[x, y + 20], [x, y + 40]]),
  ];
  if (label) ops.push(text(x + 24, y, label, 14, "left", true));
  return ops;
}

/** One element of the sheet: its drawing before the layout shift, and its identity. */
interface MockPart {
  kind: SheetItemKind;
  base: SheetOp[];
  device?: string;
  key?: string;
  view?: string;
  /** Layout shift in page units, as the layout edits set it. */
  shift: { x: number; y: number };
}

function part(
  kind: SheetItemKind,
  base: SheetOp[],
  extra: { device?: string; key?: string; view?: string } = {},
): MockPart {
  return { kind, base, shift: { x: 0, y: 0 }, ...extra };
}

/** A free text of a sheet; a multi-line text is drawn line by line. */
interface MockText {
  id: number;
  /** Sheet index. */
  sheet: number;
  x: number;
  y: number;
  text: string;
  size: number;
  bold: boolean;
}

/** A device of the panel, with the fields `set_panel_device` takes. */
interface MockDevice {
  id: string;
  kind: string;
  rating: string;
  part: string;
  comment?: string;
  bind: string;
  load: string;
  poles: number | null;
  of: string;
  form: string;
  series: string;
  from: string;
  free?: boolean;
}

function device(id: string, kind: string, extra: Partial<MockDevice> = {}): MockDevice {
  return {
    id,
    kind,
    rating: "",
    part: "",
    comment: "",
    bind: "",
    load: "",
    poles: null,
    of: "",
    form: "",
    series: "",
    from: "",
    free: false,
    ...extra,
  };
}

/** Palette of the mock: the element, its group, its kind and the prefix of its designation. */
interface PaletteDef {
  id: string;
  name: string;
  group: string;
  kind: string;
  prefix: string;
  view: "power" | "control";
}

const PALETTE_DEFS: PaletteDef[] = [
  { id: "feed/whole", name: "Ввод питания", group: "Питание и защита", kind: "feed", prefix: "W", view: "power" },
  { id: "breaker/whole", name: "Автомат", group: "Питание и защита", kind: "breaker", prefix: "QF", view: "power" },
  { id: "rcd/whole", name: "УЗО", group: "Питание и защита", kind: "rcd", prefix: "QFD", view: "power" },
  { id: "contactor/whole", name: "Контактор", group: "Коммутация", kind: "contactor", prefix: "K", view: "power" },
  { id: "aux/contact", name: "Дополнительный контакт", group: "Коммутация", kind: "aux", prefix: "S", view: "control" },
  { id: "motor/whole", name: "Двигатель", group: "Нагрузка и управление", kind: "motor", prefix: "M", view: "power" },
  { id: "button/whole", name: "Кнопка", group: "Нагрузка и управление", kind: "button", prefix: "SB", view: "control" },
  { id: "sensor/whole", name: "Датчик", group: "Нагрузка и управление", kind: "sensor", prefix: "B", view: "control" },
];

let sheetParts: Record<number, MockPart[]> = {};
let devices: MockDevice[] = [];
let texts: MockText[] = [];
let nextTextId = 2;

/** Power sheet: feed, breaker QF1, contactor K1, motor M1, wires and a dashed mechanical link. */
function powerParts(): MockPart[] {
  return [
    part("bus", [line([[200, 180], [1200, 180]], 4)]),
    part("line_row", [line([[150, 120], [150, 980]], 3), text(162, 150, "3N ~ 400 В", 12)], { device: "W1" }),
    part(
      "symbol",
      [
        line([[400, 180], [400, 240]]),
        rect(385, 240, 30, 50),
        line([[390, 246], [410, 284]]),
        line([[400, 290], [400, 360]]),
        text(430, 265, "QF1", 14, "left", true),
        text(430, 285, "C16", 12),
      ],
      { device: "QF1", view: "power", key: "power:QF1" },
    ),
    part("wire", [line([[400, 360], [400, 390], [700, 390], [700, 420]])], { key: "QF1:2>K1:1" }),
    part(
      "symbol",
      [
        line([[670, 420], [670, 520]]),
        line([[700, 420], [700, 520]]),
        line([[730, 420], [730, 520]]),
        rect(755, 460, 30, 40),
        text(800, 470, "K1", 14, "left", true),
      ],
      { device: "K1", view: "power", key: "power:K1" },
    ),
    part("wire", [line([[770, 460], [770, 400], [700, 400]], 1, true)], { key: "K1:mech" }),
    part("wire", [line([[700, 520], [700, 660]])], { key: "K1:2>M1:L1" }),
    part(
      "symbol",
      [circle(700, 720, 60), text(700, 720, "M", 40, "center", true)],
      { device: "M1", view: "power", key: "power:M1" },
    ),
    part("label", [text(712, 580, "L1", 12)], { key: "label:L1" }),
  ];
}

/** Control sheet: push button SB1 and coil K1 with a wire between them. */
function controlParts(): MockPart[] {
  return [
    part("bus", [line([[200, 160], [1200, 160]], 3)]),
    part(
      "symbol",
      [
        line([[400, 180], [400, 250]]),
        line([[380, 250], [420, 250]]),
        line([[400, 250], [400, 330]]),
        text(430, 270, "SB1", 14, "left", true),
      ],
      { device: "SB1", view: "control", key: "control:SB1" },
    ),
    part(
      "symbol",
      [
        line([[700, 180], [700, 250]]),
        rect(680, 250, 40, 40),
        line([[700, 290], [700, 360]]),
        text(730, 310, "K1", 14, "left", true),
      ],
      { device: "K1", view: "control", key: "control:K1" },
    ),
    part("wire", [line([[400, 330], [400, 380], [700, 380], [700, 360]])], { key: "SB1:2>K1:A2" }),
  ];
}

/** Puts the mock back to the first state (the tests start from it). */
export function resetPanelMock(): void {
  sheetParts = { 1: powerParts(), 2: controlParts() };
  devices = [
    device("QF1", "breaker", { rating: "C16" }),
    device("K1", "contactor", { load: "M1" }),
    device("M1", "motor", { rating: "0,75 кВт" }),
    device("SB1", "button", { bind: "start" }),
  ];
  texts = [{ id: 1, sheet: 1, x: 230, y: 110, text: "Вводной щит", size: 14, bold: false }];
  nextTextId = 2;
}

resetPanelMock();

/** Drawing ops of a part with its layout shift applied. */
function shownOps(p: MockPart): SheetOp[] {
  return p.base.map((op) => shiftOp(op, p.shift.x, p.shift.y));
}

/** Drawing of a free text: one text op per line. */
function textOps(t: MockText): SheetOp[] {
  return t.text.split("\n").map((value, i) =>
    text(t.x, t.y + i * t.size * 1.2, value, t.size, "left", t.bold),
  );
}

function sheetIdOf(index: number): string | null {
  return SHEETS[index]?.sheet_id ?? null;
}

/** Sheet index of a sheet id such as `power:0`; the mock has one sheet of each kind. */
function sheetIndexOf(sheet: string): number {
  const found = SHEETS.find((s) => s.sheet_id === sheet);
  if (!found) throw new Error(`Лист «${sheet}» не найден`);
  return found.index;
}

/** The title sheet: only the frame, the title block and the project name. */
function titleSheet(): PanelSheet {
  return {
    index: 0,
    title: SHEETS[0].title,
    page: { ...MOCK_PAGE },
    frame: frameOps(MOCK_PAGE, SHEETS[0].title, 0),
    ops: [
      text(MOCK_PAGE.w / 2, 420, PROJECT_NAME, 60, "center", true),
      text(MOCK_PAGE.w / 2, 500, "Схема щита", 30, "center"),
    ],
    items: [],
  };
}

/** A sheet of the mock built from its parts and texts; items keep their op indices. */
function buildSheet(index: number): PanelSheet {
  if (index === 0) return titleSheet();
  const list = sheetParts[index];
  if (!list) throw new Error(`Нет листа ${index}`);
  const ops: SheetOp[] = [];
  const items: SheetItem[] = [];
  for (const p of list) {
    const shown = shownOps(p);
    const start = ops.length;
    ops.push(...shown);
    const item: SheetItem = {
      kind: p.kind,
      ops: shown.map((_, i) => start + i),
      bbox: opsBox(shown),
    };
    if (p.device) item.device = p.device;
    if (p.key) item.key = p.key;
    if (p.view) item.view = p.view;
    items.push(item);
  }
  for (const t of texts) {
    if (t.sheet !== index) continue;
    // As in the real document, a free text is a label item under the key `text:<id>`.
    const shown = textOps(t);
    const start = ops.length;
    ops.push(...shown);
    items.push({ kind: "label", key: `text:${t.id}`, ops: shown.map((_, i) => start + i), bbox: opsBox(shown) });
  }
  const info = SHEETS[index];
  return {
    index,
    title: info.title,
    page: { ...MOCK_PAGE },
    frame: frameOps(MOCK_PAGE, info.title, index),
    ops,
    items,
  };
}

/** The panel document of the mock: A3, the three sheets and their format settings. */
export function mockPanelSheets(): PanelSheets {
  return {
    format: "A3",
    lang: "ru",
    page: { ...MOCK_PAGE },
    sheets: SHEETS.map((s) => ({ ...s })),
    errors: 1,
  };
}

/** One sheet of the mock; an unknown index is an error with a Russian text. */
export function mockPanelSheet(index: number): PanelSheet {
  return buildSheet(index);
}

// ---- hit test, palette, drop, layout ----

function inside(box: [number, number, number, number], x: number, y: number, tol: number): boolean {
  const [bx, by, bw, bh] = box;
  return x >= bx - tol && x <= bx + bw + tol && y >= by - tol && y <= by + bh + tol;
}

function segmentDistance(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax;
  const dy = by - ay;
  const len2 = dx * dx + dy * dy;
  const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / len2));
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}

/** Terminal points of a symbol: the middle of its top and bottom edges. */
function portPoints(p: MockPart): { port: string; x: number; y: number }[] {
  const [bx, by, bw, bh] = opsBox(shownOps(p));
  return [
    { port: "1", x: bx + bw / 2, y: by },
    { port: "2", x: bx + bw / 2, y: by + bh },
  ];
}

/** What is under a point of a mock sheet: ports first, then texts, symbols, labels, wires. */
export function mockPanelHit(index: number, x: number, y: number, tol: number): PanelHit | null {
  const list = sheetParts[index] ?? [];
  for (const p of list) {
    if (p.kind !== "symbol" || !p.device) continue;
    for (const port of portPoints(p)) {
      if (Math.hypot(x - port.x, y - port.y) <= tol) {
        return { what: "port", device: p.device, port: port.port, x: port.x, y: port.y };
      }
    }
  }
  for (const t of texts) {
    if (t.sheet === index && inside(opsBox(textOps(t)), x, y, tol)) return { what: "text", id: t.id };
  }
  for (const p of list) {
    if (p.kind === "symbol" && p.device && p.view && p.key && inside(opsBox(shownOps(p)), x, y, tol)) {
      return { what: "symbol", device: p.device, view: p.view, key: p.key };
    }
  }
  for (const p of list) {
    if (p.kind === "label" && p.key && inside(opsBox(shownOps(p)), x, y, tol)) {
      return { what: "label", key: p.key };
    }
  }
  for (const p of list) {
    if (p.kind !== "wire" || !p.key) continue;
    const near = shownOps(p).some(
      (op) =>
        op.op === "line" &&
        op.points.some(
          (pt, i) =>
            i > 0 &&
            segmentDistance(x, y, op.points[i - 1][0], op.points[i - 1][1], pt[0], pt[1]) <= tol,
        ),
    );
    if (near) return { what: "wire", key: p.key };
  }
  return null;
}

/** A connection is not drawn in the browser run: the mock answers ok and keeps the sheet as it is. */
export function mockPanelConnect(): { ok: true } {
  return { ok: true };
}

/** The palette of the mock, grouped as the palette of the egui editor. */
export function mockPanelPalette(): PaletteGroup[] {
  const groups = new Map<string, PaletteGroup>();
  for (const def of PALETTE_DEFS) {
    let group = groups.get(def.group);
    if (!group) {
      group = { group: def.group, items: [] };
      groups.set(def.group, group);
    }
    group.items.push({
      id: def.id,
      name: def.name,
      preview: { w: 60, h: 80, ops: symbolOps(30, 40, "") },
    });
  }
  return [...groups.values()];
}

/** The first free designation of the prefix: QF1, QF2, ... */
function freeDeviceId(prefix: string): string {
  for (let n = 1; ; n++) {
    const id = `${prefix}${n}`;
    if (!devices.some((d) => d.id === id)) return id;
  }
}

/** Adds a device of the palette to a sheet at the point, as the drop of the egui editor does. */
export function mockPanelDrop(args: PanelDropArgs): { id: string } {
  const def = PALETTE_DEFS.find((d) => d.id === args.palette_id);
  if (!def) throw new Error(`В палитре нет элемента «${args.palette_id}»`);
  const list = sheetParts[args.index];
  if (!list) throw new Error("На титульном листе нет элементов щита");
  const id = freeDeviceId(def.prefix);
  const free = !["feed", "aux", "sensor", "button"].includes(def.kind);
  devices.push(device(id, def.kind, { free }));
  list.push(
    part("symbol", symbolOps(args.x, args.y, id), {
      device: id,
      view: def.view,
      key: `${def.view}:${id}`,
    }),
  );
  return { id };
}

function findPart(key: string): MockPart | undefined {
  for (const list of Object.values(sheetParts)) {
    const found = list.find((p) => p.key === key);
    if (found) return found;
  }
  return undefined;
}

/** Layout edit of the mock: moves add to the shift, reset clears it; break points and supply lines do nothing. */
export function mockPanelLayoutEdit(edit: PanelLayoutEdit): { ok: true } {
  if (edit.kind === "add_point" || edit.kind === "move_point" || edit.kind === "remove_point" || edit.kind === "bus_to" || edit.kind === "line_to" || edit.kind === "label_style") {
    return { ok: true };
  }
  if (edit.kind === "move_many") {
    for (const key of edit.keys) {
      const q = findPart(key);
      if (q) q.shift = { x: q.shift.x + edit.dx, y: q.shift.y + edit.dy };
    }
    return { ok: true };
  }
  const p = findPart(edit.key);
  if (!p) throw new Error(`На листах нет элемента «${edit.key}»`);
  if (edit.kind === "reset") {
    p.shift = { x: 0, y: 0 };
  } else if (edit.kind === "move") {
    // Page units, like the backend.
    p.shift = { x: p.shift.x + edit.dx, y: p.shift.y + edit.dy };
  }
  return { ok: true };
}

/**
 * Devices of the symbols and wires of sheet `index` whose boxes lie inside the frame (page units,
 * any corner order), as the frame of the egui editor takes them.
 */
export function mockPanelGroup(
  index: number,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
): { devices: string[]; wires: string[] } {
  const left = Math.min(x0, x1);
  const right = Math.max(x0, x1);
  const top = Math.min(y0, y1);
  const bottom = Math.max(y0, y1);
  const devices = new Set<string>();
  const wires: string[] = [];
  for (const item of mockPanelSheet(index).items) {
    const [x, y, w, h] = item.bbox;
    if (x < left || y < top || x + w > right || y + h > bottom) continue;
    if (item.kind === "wire" && item.key) wires.push(item.key);
    else if (item.kind === "symbol" && item.device) devices.add(item.device);
  }
  return { devices: [...devices], wires };
}

/** The browser run keeps no copies of devices: a paste answers no new designations. */
export function mockPanelPaste(): string[] {
  return [];
}

/** Removes a wire of the mock by its key. */
export function mockPanelDelete(key: string): { ok: true } {
  for (const list of Object.values(sheetParts)) {
    const at = list.findIndex((p) => p.kind === "wire" && p.key === key);
    if (at >= 0) {
      list.splice(at, 1);
      return { ok: true };
    }
  }
  throw new Error(`На листах нет провода «${key}»`);
}

/** The devices of the mock as the tree lists them. */
export function mockPanelDeviceList(): { id: string; kind: string }[] {
  return devices.map((d) => ({ id: d.id, kind: d.kind }));
}

// ---- commands of the mock (`run_command` in the browser) ----

function str(a: Record<string, unknown>, key: string): string {
  const v = a[key];
  if (typeof v !== "string" || v === "") throw new Error(`нужен аргумент «${key}»`);
  return v;
}

function readPanel(): unknown {
  return {
    supply: "ac400",
    devices: devices.map((d) => ({ ...d })),
    texts: texts.map((t) => ({
      text_id: t.id,
      sheet: sheetIdOf(t.sheet) ?? "",
      x_mm: t.x / 4,
      y_mm: t.y / 4,
      text: t.text,
      size: t.size,
      bold: t.bold,
    })),
    layout: [],
    free_tags: [],
    links: [],
  };
}

const TEXT_FIELDS = ["rating", "part", "comment", "bind", "load", "of", "series", "from"] as const;

function setDevice(a: Record<string, unknown>): unknown {
  const id = str(a, "id");
  const d = devices.find((x) => x.id === id);
  if (!d) throw new Error(`в щите нет устройства «${id}»`);
  for (const f of TEXT_FIELDS) {
    if (f in a) d[f] = String(a[f] ?? "");
  }
  if ("form" in a) d.form = String(a.form ?? "");
  if ("poles" in a) d.poles = a.poles === null || a.poles === "" ? null : Number(a.poles);
  const next = typeof a.new_id === "string" && a.new_id !== "" ? a.new_id : null;
  if (next && next !== id) {
    if (devices.some((x) => x.id === next)) throw new Error(`обозначение «${next}» уже занято`);
    d.id = next;
    for (const list of Object.values(sheetParts)) {
      for (const p of list) {
        if (p.device !== id) continue;
        p.device = next;
        if (p.kind === "symbol" && p.view) p.key = `${p.view}:${next}`;
      }
    }
  }
  return { ok: true };
}

function reconnectDevice(a: Record<string, unknown>): unknown {
  const id = str(a, "id");
  const d = devices.find((x) => x.id === id);
  if (!d) throw new Error(`в щите нет устройства «${id}»`);
  if (a.disconnected === true || a.fed_by === "?") {
    for (const x of devices) {
      if (x.load === id) x.load = "";
      if (x.from === id) x.from = "";
    }
    d.load = "";
    d.from = "";
    d.free = true;
    return { ok: true };
  }
  if ("fed_by" in a) {
    for (const x of devices) {
      if (x.load === id) x.load = "";
    }
    d.from = "";
    d.free = false;
    const parentId = typeof a.fed_by === "string" && a.fed_by !== "" ? a.fed_by : null;
    if (parentId) {
      const parent = devices.find((x) => x.id === parentId);
      if (!parent) throw new Error(`нет устройства «${parentId}»`);
      if (parent.kind !== "feed") {
        if (parent.load && parent.load !== id) d.from = parent.id;
        else parent.load = id;
      }
    }
  }
  if ("bind" in a) d.bind = String(a.bind ?? "");
  return { ok: true };
}

function removeDevice(id: string): unknown {
  if (!devices.some((d) => d.id === id)) throw new Error(`в щите нет устройства «${id}»`);
  devices = devices.filter((d) => d.id !== id);
  for (const list of Object.values(sheetParts)) {
    for (let i = list.length - 1; i >= 0; i--) {
      const p = list[i];
      const wireOfDevice = p.kind === "wire" && (p.key ?? "").split(/[:>]/).includes(id);
      if (p.device === id || wireOfDevice) list.splice(i, 1);
    }
  }
  return { ok: true };
}

function setText(a: Record<string, unknown>): unknown {
  if (a.remove === true) {
    const id = Number(a.text_id);
    if (!texts.some((t) => t.id === id)) throw new Error(`на листах нет надписи ${id}`);
    texts = texts.filter((t) => t.id !== id);
    return { ok: true, text_id: id };
  }
  const x = a.x_mm === undefined ? undefined : Number(a.x_mm) * 4;
  const y = a.y_mm === undefined ? undefined : Number(a.y_mm) * 4;
  if (a.text_id !== undefined && a.text_id !== null) {
    const id = Number(a.text_id);
    const t = texts.find((v) => v.id === id);
    if (!t) throw new Error(`на листах нет надписи ${id}`);
    if (typeof a.text === "string") t.text = a.text;
    if (a.size !== undefined) t.size = Number(a.size);
    if (a.bold !== undefined) t.bold = Boolean(a.bold);
    if (x !== undefined && y !== undefined) {
      t.x = x;
      t.y = y;
    }
    return { ok: true, text_id: id };
  }
  const sheet = sheetIndexOf(str(a, "sheet"));
  if (x === undefined || y === undefined) throw new Error("для новой надписи нужны «x_mm» и «y_mm»");
  const id = nextTextId++;
  texts.push({
    id,
    sheet,
    x,
    y,
    text: str(a, "text"),
    size: a.size === undefined ? 17 : Number(a.size),
    bold: Boolean(a.bold),
  });
  return { ok: true, text_id: id };
}

/** Port position `D:P` on the sheets of the mock; the sheet index too. */
function findPort(ref: string): { sheet: number; x: number; y: number } {
  const at = ref.lastIndexOf(":");
  const device = ref.slice(0, at);
  const port = ref.slice(at + 1);
  for (const [index, list] of Object.entries(sheetParts)) {
    for (const p of list) {
      if (p.kind !== "symbol" || p.device !== device) continue;
      const found = portPoints(p).find((v) => v.port === port);
      if (found) return { sheet: Number(index), x: found.x, y: found.y };
    }
  }
  throw new Error(`нет порта «${ref}»`);
}

/** Links two terminals with a wire drawn as a three-segment route. */
function linkTerminals(from: string, to: string): unknown {
  const a = findPort(from);
  const b = findPort(to);
  const midY = (a.y + b.y) / 2;
  sheetParts[a.sheet].push(
    part("wire", [line([[a.x, a.y], [a.x, midY], [b.x, midY], [b.x, b.y]])], { key: `${from}>${to}` }),
  );
  return { ok: true };
}

/** A fixed answer of the mock PDF build; no file is written in the browser. */
function buildPdf(a: Record<string, unknown>): unknown {
  const format = typeof a.format === "string" ? a.format : "a3";
  return { file: `Насос-${format}.pdf`, sheets: SHEETS.length, wires: 0 };
}

/**
 * Commands of the panel the mock answers; `null` for any other name, which goes to the
 * generic mock. `changed` says the project was edited.
 */
export function mockPanelRun(name: string, args: unknown): { result: unknown; changed: boolean } | null {
  const a = (args ?? {}) as Record<string, unknown>;
  switch (name) {
    case "get_panel":
      return { result: readPanel(), changed: false };
    case "set_panel_device":
      return { result: setDevice(a), changed: true };
    case "reconnect_panel_device":
      return { result: reconnectDevice(a), changed: true };
    case "remove_panel_device":
      return { result: removeDevice(str(a, "id")), changed: true };
    case "set_panel_text":
      return { result: setText(a), changed: true };
    case "link_panel_terminals":
      return { result: linkTerminals(str(a, "from"), str(a, "to")), changed: true };
    case "build_panel":
      return { result: buildPdf(a), changed: false };
    default:
      return null;
  }
}
