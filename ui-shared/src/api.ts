// Typed wrapper over the Tauri commands of the CrabLogic backend (crates/crab-tauri).
// Outside Tauri (plain `npm run dev` in a browser) every call returns mock data.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  mockBlockInfo,
  mockCommand,
  mockLibrary,
  mockLogicView,
  mockProjectTree,
  mockRedo,
  mockUndo,
  resetMockLogic,
  mockCanRedo,
  mockCanUndo,
} from "./logic/mock";
import { mockSimEngine, mockSimStart, mockSimStop, mockSimSubscribe } from "./logic/simMock";
import {
  mockPanelDeviceList,
  mockPanelDelete,
  mockPanelConnect,
  mockPanelDrop,
  mockPanelGroup,
  mockPanelHit,
  mockPanelLayoutEdit,
  mockPanelPalette,
  mockPanelPaste,
  mockPanelRun,
  mockPanelSheet,
  mockPanelSheets,
} from "./panel/mock";

export interface Status {
  path: string | null;
  name: string | null;
  dirty: boolean;
  can_undo: boolean;
  can_redo: boolean;
  blocks_count: number;
  errors_count: number;
  version: string;
}

export interface SheetInfo {
  number: number;
  /** The name, or `Лист N` when it has none. */
  title: string;
  /** The sheet's own name and comment (may be empty), shown in its header as in egui. */
  name: string;
  comment: string;
  /** The blocks of the sheet run in a background task (core 0). */
  background: boolean;
  /** The sheet is left out of the check and the build. */
  disabled: boolean;
}

/** A change of the logic sheets (`sheet_edit`, specs/tauri-ui/sheets.md). */
export type SheetEdit =
  | { action: "set_info"; number: number; name: string; comment: string; background: boolean; disabled: boolean }
  | { action: "swap"; a: number; b: number }
  | { action: "delete"; number: number };

/** A tag: a physical input or output. `placed` when a tag or its copy stands on a sheet. */
export interface IoPoint {
  id: string;
  kind: string;
  pin: string;
  /** False when the pin is not set («не подключён»). */
  wired: boolean;
  placed: boolean;
  /** Type of the main port: bool, int, float, string or any. */
  ty: PortTy;
}

export interface VariableInfo {
  name: string;
  ty: string;
  description: string;
  /** Some read or write block (or a binding) uses the variable. */
  used: boolean;
  /** Initial value as JSON, or null. */
  init: unknown;
  /** Kept in flash and restored after a reset. */
  retain: boolean;
}

export interface PanelDevice {
  id: string;
  kind: string;
}

export interface Tree {
  name: string;
  board: string;
  /** Name of the board people read, for «Контроллер: имя (плата)». */
  board_name: string;
  sheets: SheetInfo[];
  inputs: IoPoint[];
  outputs: IoPoint[];
  variables: VariableInfo[];
  panel_devices: PanelDevice[];
  expanders: ExpanderItem[];
  /** User blocks that came with the project and are not in the user library. */
  project_blocks: ProjectBlockItem[];
  arrays: ArrayItem[];
  structs: StructItem[];
  network: NetworkTree;
  uart: UartTree;
  i2c: I2cTree;
  modbus: RoleGroup[];
  radio: RoleGroup[];
  displays: DisplayGroup[];
}

/** A block row of the UART, Modbus, radio and display folders. */
export interface BlockRow {
  id: string;
  caption: string;
  /** Signal type for the colour (Modbus tags); empty — the text colour. */
  ty: string;
  placed: boolean;
}

/** One `[[uart]]` of `project.toml`. */
export interface UartConfig {
  number: number;
  speed: number;
  format: string;
  rx: number;
  tx: number;
  de: number;
  rx_buffer: number;
}

export interface UartItem {
  number: number;
  /** Settings when the UART is switched on. */
  config: UartConfig | null;
  /** A settings block that sets the UART up: then it has no switch. */
  block: string | null;
  pullable?: boolean;
  control?: string | null;
  users: string[];
  /** The chip of the board has no such UART. */
  missing: boolean;
}

/** The shared I2C bus of the project («Шина I²C»). */
export interface I2cTree {
  /** The project sets the bus; otherwise the board's default bus applies. */
  set: boolean;
  sda: number;
  scl: number;
  /** Blocks and expanders on the bus. */
  users: string[];
  /** The board's pins that can carry the bus; a pin another block holds is not free. */
  pins: I2cPin[];
}

export interface I2cPin {
  gpio: number;
  text: string;
  free: boolean;
}

export interface UartTree {
  ports: UartItem[];
  reads: BlockRow[];
  sends: BlockRow[];
  can_add_read: boolean;
  read_ports?: number[];
}

export interface TagItem extends BlockRow {
  conflicts: string[];
}

export interface RoleGroup {
  kind: string;
  caption: string;
  hint: string;
  can_add: boolean;
  blocks: {
    row: BlockRow;
    /** A Modbus master: its slave devices; null for others. */
    devices: { id: string; caption: string; tags: TagItem[] }[] | null;
    full: boolean;
    /** Tags of a Modbus slave role. */
    tags: TagItem[];
  }[];
}

export interface DisplayGroup {
  kind: string;
  caption: string;
  displays: { row: BlockRow; menu: boolean }[];
}

export type ZigbeeVirtualKind =
  | "light"
  | "plug"
  | "temp"
  | "dimmer"
  | "color_light"
  | "plug_meter"
  | "motion"
  | "contact"
  | "illuminance"
  | "thermostat"
  | "switch"
  | "button"
  | "relay"
  | "meter";

export type BusEdit =
  | { action: "uart_toggle"; number: number; on: boolean }
  | { action: "uart_read_add"; port: number }
  | { action: "uart_place"; number: number; sheet: number; x: number; y: number }
  | { action: "i2c_set"; sda: number; scl: number }
  | { action: "i2c_clear" }
  | { action: "uart_set" | "uart_migrate"; config: UartConfig }
  | { action: "add"; kind: string }
  | { action: "add_device"; master: string }
  | { action: "add_tag"; owner: string }
  | { action: "remove"; id: string }
  | { action: "display_menu"; display: string; on: boolean }
  | { action: "zigbee_device_add"; kind: ZigbeeVirtualKind; name: string }
  | { action: "zigbee_device_remove"; id: string }
  | { action: "zigbee_endpoint_add"; device_id: string }
  | { action: "zigbee_endpoint_move"; block_id: string; device_id: string };

/** The «Сеть» folder: services are hidden blocks, their settings are the block's parameters. */
export interface NetworkTree {
  /** Wi-Fi and Ethernet; the web interface and MQTT once one of them is on. */
  services: ServiceItem[];
  topics: TopicItem[];
  /** Available with backends that support adding Sparkplug blocks. */
  sparkplug?: SparkplugItem[];
  /** Missing only when this editor is attached to an older backend. */
  modbus_enabled?: boolean;
  zigbee?: ZigbeeTree;
  /** Pages of the web interface with their widgets; empty while it has no block. */
  pages: { name: string; widgets: WidgetItem[] }[];
}

export interface ZigbeeDeviceTree {
  id: string;
  name: string;
  slot: number;
  kind: ZigbeeVirtualKind | string;
  kind_label: string;
  endpoints: BlockRow[];
}

export interface ZigbeeTree {
  enabled: boolean;
  join: BlockRow[];
  devices?: ZigbeeDeviceTree[];
  on_off: BlockRow[];
  sensors?: BlockRow[];
}

export interface ServiceItem {
  kind: string;
  title: string;
  /** Id of the service block; null while the service is off. */
  id: string | null;
  on: boolean;
  placed: boolean;
  /** The whole block can be dragged onto a sheet. */
  pullable: boolean;
}

export interface TopicItem {
  kind: "mqtt_publish" | "mqtt_subscribe";
  id: string;
  topic: string;
  placed: boolean;
}

export type SparkplugKind = "sparkplug_node" | "sparkplug_metric" | "sparkplug_command";

export interface SparkplugItem {
  kind: SparkplugKind;
  id: string;
  caption: string;
  placed: boolean;
}

export interface WidgetItem {
  id: string;
  caption: string;
  placed: boolean;
}

export type ServiceEdit =
  | { action: "toggle"; kind: string; on: boolean }
  | { action: "add_topic"; kind: "mqtt_publish" | "mqtt_subscribe" }
  | { action: "add_sparkplug"; kind: SparkplugKind };

/** Type of an array element or a structure field. */
export type ElemType = "bool" | "int" | "float" | "byte" | "string";
export type ScalarValue = boolean | number | string;

/** An array as `logic.toml` keeps it; empty fields are left out. */
export interface ArrayVar {
  name: string;
  type: ElemType;
  len: number;
  items?: ScalarValue[];
  description?: string;
}

export interface ArrayItem extends ArrayVar {
  /** A block works on the array. */
  used: boolean;
}

export interface StructField {
  name: string;
  type: ElemType;
  init?: ScalarValue;
}

/** A structure as `logic.toml` keeps it: the fields are under `field`. */
export interface StructVar {
  name: string;
  field?: StructField[];
  description?: string;
}

export interface StructItem extends StructVar {
  /** A block of the structure stands on a sheet. */
  placed: boolean;
}

/** A change of the arrays and structures (`data_edit`); one undo step each. */
export type DataEdit =
  | { action: "set_array"; old: string | null; array: ArrayVar }
  | { action: "remove_array"; name: string }
  | { action: "set_struct"; old: string | null; structure: StructVar }
  | { action: "remove_struct"; name: string }
  | {
      action: "add_struct_block";
      kind: "struct_pack" | "struct_unpack";
      name: string;
      sheet: number;
      x: number;
      y: number;
    };

/** An I²C port expander of the board (commands `set_expander`, `remove_expander`). */
export interface ExpanderItem {
  id: string;
  /** As the command takes it: pcf8574, pcf8574a, pcf8575. */
  chip: string;
  chip_name: string;
  address: number;
  /** Bus pins; -1 — the default bus of the board. */
  sda: number;
  scl: number;
  period: string;
  taken: number;
  pins: number;
}

export interface ProjectBlockItem {
  type: string;
  name: string;
  description: string;
  group: string;
}

// ---- logic canvas (contract: specs/tauri-ui/logic-api.md) ----

/** Value type of a port; `any`, `number` and `same` are generic. */
export type PortTy = "bool" | "int" | "float" | "string" | "any" | "number" | "same";

/** Drawing shape of a block: a box, a variable read (`get`) or a variable write (`set`). */
export type ViewShape = "box" | "get" | "set";

export interface ViewPort {
  name: string;
  label: string;
  ty: PortTy;
  inverted: boolean;
  /** Constant on an input, as text (`"true"`, `"5"`, `"5s"`), or null. Inputs only. */
  value?: string | null;
  /** What an input with nothing on it reads (its default), as text. Inputs only. */
  free?: string | null;
}

export interface ViewBlock {
  id: string;
  kind: string;
  label: string;
  group: string;
  shape: ViewShape;
  retained?: boolean;
  write_on_change?: boolean;
  sheet: number;
  x: number;
  y: number;
  w: number;
  h: number;
  inputs: ViewPort[];
  outputs: ViewPort[];
  note: string | null;
  /** A widget card: the constructor that a double click opens. */
  page?: "web" | "screens" | null;
  /** For a widget card: the caption of its widget, shown over the block instead of the id. */
  title?: string | null;
  /** Id of the tag (board input or output) this block shows, for a tag and its copies. */
  tag?: string | null;
  /** Place in the scan, from 1; 0 while the check has errors (specs/canvas-rules). */
  order?: number;
  /** `bg` for a block of a background sheet. */
  task?: "bg" | null;
}

export interface ViewLink {
  /** `block.port` of the source output. */
  from: string;
  /** `block.port` of the target input. */
  to: string;
  ty: PortTy;
  /** Hand-set x of the vertical segment of the wire, sheet px. */
  bend?: number;
  /** Hand-set y of the horizontal segment of the wire, sheet px. */
  bend_y?: number;
}

export interface LogicView {
  sheets: SheetInfo[];
  blocks: ViewBlock[];
  links: ViewLink[];
  /** Links to widgets of the web page or of the screens: marks at the port, not blocks. */
  page_refs?: PageRef[];
  /** Wires laid by `crab-layout`, in sheet coordinates (`view.rs`, `ViewRoute`). */
  routes?: ViewRoute[];
  /** «Выполнить после» links, drawn dashed. */
  order_links?: OrderLink[];
}

export type RoutePoint = [number, number];

/** The wires of one output (`view.rs`, `ViewRoute`). */
export interface ViewRoute {
  /** `block.port` of the output. */
  from: string;
  sheet: number;
  segments: [RoutePoint, RoutePoint][];
  /** Where a branch leaves the trunk: a dot. */
  junctions: RoutePoint[];
  /** Inputs no wire reaches with the clearances kept (`block.port`). */
  broken: string[];
  /** The wire of each routed input, corner to corner. */
  branches: { to: string; points: RoutePoint[] }[];
}

/** Block `after` runs after block `before` though no link joins them. */
export interface OrderLink {
  after: string;
  before: string;
}

/** One end of a link to a page widget, seen from the block on the sheet (`view.rs`, `PageRef`). */
export interface PageRef {
  block: string;
  port: string;
  side: "in" | "out";
  widget: string;
  /** `widget.port` at the other end. */
  peer: string;
  caption: string;
  page: "web" | "screens";
}

/** Kind of a parameter, as in `block.toml` (serde names of `ParamKind`). */
export type ParamKind = "bool" | "int" | "float" | "string" | "duration" | "pin";

export interface ParamChoice {
  value: unknown;
  label: string;
}

export interface ParamInfo {
  name: string;
  label: string;
  kind: ParamKind;
  /** Current value, in the same JSON that `set_params` accepts. */
  value: unknown;
  default: unknown;
  min: number | null;
  max: number | null;
  choices: ParamChoice[];
  description: string;
  as_input: boolean;
  /** Whether the parameter can be turned into an input of the block (`set_param_input`). */
  can_input?: boolean;
  /** Board pins a `pin` param can take, when the board has a pin table; taken ones are not free. */
  pins?: PinChoice[];
  /** This param is the key of values kept on this computer; the name of the param they belong to. */
  saved_for?: string | null;
}

export interface PinChoice {
  gpio: number;
  text: string;
  free: boolean;
  /** The block parameter holding a taken pin; absent for a UART pin. */
  holder?: { block: string; param: string };
}

export interface BlockInfo {
  id: string;
  kind: string;
  name: string;
  description: string;
  params: ParamInfo[];
  /** The block's help `docs.md` (Markdown), or null. */
  docs?: string | null;
  /** For a widget card on a sheet: the widgets it can show (itself included); empty otherwise. */
  widgets?: WidgetChoice[];
  /** For a widget card: the id of the widget it shows. */
  shown?: string | null;
}

/** A widget of the web page or of a screen that a card can show. */
export interface WidgetChoice {
  id: string;
  /** The web page, or the screen of a display, the widget stands on. */
  group: string;
  title: string;
  /** Actual value-port type; empty for decorations. */
  ty?: string;
  /** The widget already stands on a sheet. */
  placed: boolean;
}

/** The widgets of the web page or of the screens. */
export function widgetChoices(screen: boolean): Promise<WidgetChoice[]> {
  if (!hasBackend()) return mockCall([]);
  return callBackend<WidgetChoice[]>("widget_choices", { screen });
}

export interface LibraryItem {
  type: string;
  name: string;
  group: string;
  description: string;
  /** A user block (from the user library or the open project); missing for built-in blocks. */
  user?: boolean;
}

/** True when the page runs inside the Tauri shell rather than a plain browser. */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** True when the page is served by `crablogic-server` (browser demo mode). */
export function isServer(): boolean {
  return (
    typeof window !== "undefined" &&
    (window as unknown as { __CRAB_SERVER_MODE__?: boolean }).__CRAB_SERVER_MODE__ === true
  );
}

function hasBackend(): boolean {
  return isTauri() || isServer();
}

async function parseServerError(res: Response): Promise<Error> {
  const text = await res.text();
  try {
    const parsed = JSON.parse(text) as { error?: unknown };
    if (typeof parsed?.error === "string" && parsed.error.length > 0) {
      return new Error(parsed.error);
    }
  } catch {
    // Plain text error body.
  }
  return new Error(text || `HTTP ${res.status}`);
}

async function callBackend<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri()) return invoke<T>(cmd, args);
  const res = await fetch(`/demo/api/cmd/${encodeURIComponent(cmd)}`, {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(args ?? {}),
  });
  if (!res.ok) throw await parseServerError(res);
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

// Shared auto-reconnecting WebSocket for server demo events (`sim`, `project-changed`).
type ServerEventListener = (payload: unknown) => void;
const serverListeners = new Map<string, Set<ServerEventListener>>();
let serverWs: WebSocket | null = null;
let serverWsTimer: number | null = null;
let serverWsDelay = 1000;

function totalServerListeners(): number {
  let n = 0;
  for (const set of serverListeners.values()) n += set.size;
  return n;
}

function ensureServerWs(): void {
  if (typeof window === "undefined" || serverWs || totalServerListeners() === 0) return;
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  const ws = new WebSocket(`${proto}//${window.location.host}/demo/ws`);
  serverWs = ws;
  ws.onopen = () => {
    serverWsDelay = 1000;
  };
  ws.onmessage = (ev) => {
    try {
      const msg = JSON.parse(String(ev.data)) as { event?: string; payload?: unknown };
      if (!msg?.event) return;
      const set = serverListeners.get(msg.event);
      if (!set) return;
      for (const cb of [...set]) cb(msg.payload);
    } catch {
      // Ignore malformed frames.
    }
  };
  ws.onclose = () => {
    if (serverWs === ws) serverWs = null;
    if (totalServerListeners() > 0 && serverWsTimer === null) {
      const wait = serverWsDelay;
      serverWsDelay = Math.min(5000, serverWsDelay * 2);
      serverWsTimer = window.setTimeout(() => {
        serverWsTimer = null;
        ensureServerWs();
      }, wait);
    }
  };
  ws.onerror = () => {
    ws.close();
  };
}

function subscribeServerEvent<T>(event: string, cb: (payload: T) => void): () => void {
  let set = serverListeners.get(event);
  if (!set) {
    set = new Set();
    serverListeners.set(event, set);
  }
  const wrapped: ServerEventListener = (p) => cb(p as T);
  set.add(wrapped);
  ensureServerWs();
  return () => {
    set?.delete(wrapped);
    if (totalServerListeners() === 0) {
      if (serverWsTimer !== null) {
        window.clearTimeout(serverWsTimer);
        serverWsTimer = null;
      }
      serverWs?.close();
      serverWs = null;
    }
  };
}

/** Loads a built-in example into the current browser demo session. */
export async function openDemoExample(id: string): Promise<Status> {
  const res = await fetch("/demo/api/open-example", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id }),
  });
  if (!res.ok) throw await parseServerError(res);
  return (await res.json()) as Status;
}

/** Uploads a `.crab` project file from the user's computer into the current browser demo session. */
export async function uploadDemoProject(file: File): Promise<Status> {
  const res = await fetch(`/demo/api/upload-project?name=${encodeURIComponent(file.name)}`, {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/octet-stream" },
    body: file,
  });
  if (!res.ok) throw await parseServerError(res);
  return (await res.json()) as Status;
}

/** Downloads the current demo session's project as a `.crab` file. */
export function downloadDemoProject(): void {
  const a = document.createElement("a");
  a.href = "/demo/api/download-project";
  a.download = "";
  document.body.appendChild(a);
  a.click();
  a.remove();
}

let mockStatus: Status = {
  path: null,
  name: "pump",
  dirty: false,
  can_undo: false,
  can_redo: false,
  blocks_count: 0,
  errors_count: 0,
  version: "dev",
};

/** Mock status after an edit that changed the logic in memory. */
function mockEdited(): void {
  mockStatus = {
    ...mockStatus,
    dirty: true,
    can_undo: mockCanUndo(),
    can_redo: mockCanRedo(),
  };
}

function mockCall<T>(value: T): Promise<T> {
  return Promise.resolve(value);
}

export function openProject(path: string): Promise<Status> {
  if (!isTauri()) {
    mockStatus = { ...mockStatus, path, name: path.split(/[\/]/).pop() ?? path, dirty: false };
    resetMockLogic();
    mockStatus = { ...mockStatus, can_undo: false, can_redo: false };
    return mockCall(mockStatus);
  }
  return invoke<Status>("open_project", { path });
}

/** The system file dialog; null when cancelled or outside Tauri (the path is typed then). */
export function pickProjectFile(): Promise<string | null> {
  if (!isTauri()) return mockCall(null);
  return invoke<string | null>("pick_project_file");
}

/** The system "save as" dialog (the board copy by default); null when cancelled. */
export function pickSaveProjectFile(title?: string, fileName?: string): Promise<string | null> {
  if (!isTauri()) return mockCall(null);
  return invoke<string | null>("pick_save_project_file", { title, fileName });
}

/** A board found in the network; `only_port` — only TCP 4040 answered, nothing else is known. */
export interface FoundBoard {
  ip: string;
  id: string;
  chip: string;
  master: string;
  hash: string | null;
  has_key: boolean;
  /** The board accepts the network without a key (the project allows an open network). */
  open: boolean;
  name: string;
  only_port: boolean;
}

/** Searches the network for boards (about 4 s); `hostsFirst` are addresses to try first. */
export function findBoards(hostsFirst: string[]): Promise<FoundBoard[]> {
  if (!isTauri()) return mockCall([]);
  return invoke<FoundBoard[]>("find_boards", { hostsFirst });
}

export interface FoundMqttBoard {
  board: { id: string; name: string; chip: string; version: string; build_id: string; capabilities: string };
  verified: boolean;
}

/** Read-only, challenge-bound search over an explicitly provisioned MQTT broker. */
export function findMqttBoards(): Promise<FoundMqttBoard[]> {
  if (!isTauri()) return mockCall([]);
  return invoke<FoundMqttBoard[]>("find_mqtt_boards");
}

/** Network address the board on `port` reports over USB; null when it is not on a network. */
export function boardIpUsb(port: string): Promise<string | null> {
  if (!isTauri()) return mockCall(null);
  return invoke<string | null>("board_ip_usb", { port });
}

/**
 * Reads the copy of the project stored on the board into `output` (`link`: port name, `tcp:host`, IP or null).
 * Rejects with the Russian error text; see `needsPassword` for the password case.
 */
export function pullProject(link: string | null, password: string | null, output: string): Promise<string> {
  if (!isTauri()) return Promise.reject(new Error("Выгрузка с платы работает только в приложении"));
  return invoke<string>("pull_project", { link, password, output });
}

/** `force` writes over a project file that another program changed (the error starts with `CHANGED_ON_DISK`). */
export const CHANGED_ON_DISK = "changed-on-disk:";

/** `saveProjectAs` without `overwrite` refuses an existing file; the error starts with `ALREADY_EXISTS`. */
export const ALREADY_EXISTS = "already-exists:";

export function saveProject(force = false): Promise<Status> {
  if (!isTauri()) {
    mockStatus = { ...mockStatus, dirty: false };
    return mockCall(mockStatus);
  }
  return invoke<Status>("save_project", { force });
}

export function saveProjectAs(path: string, overwrite = false): Promise<Status> {
  if (!isTauri()) {
    mockStatus = { ...mockStatus, path, name: path.split(/[\/]/).pop() ?? path, dirty: false };
    return mockCall(mockStatus);
  }
  return invoke<Status>("save_project_as", { path, overwrite });
}

export function undo(): Promise<Status> {
  if (!hasBackend()) {
    if (mockUndo()) mockEdited();
    return mockCall(mockStatus);
  }
  return callBackend<Status>("undo");
}

export function redo(): Promise<Status> {
  if (!hasBackend()) {
    if (mockRedo()) mockEdited();
    return mockCall(mockStatus);
  }
  return callBackend<Status>("redo");
}

/** Opens the project page in the system browser and returns its address. Active USB debugging allows widget control through forcing. Without it, the page is a preview. */
export function openWebPreview(): Promise<string> {
  if (!isTauri()) {
    window.open("/designer?view=1", "_blank");
    return mockCall("/designer?view=1");
  }
  return invoke<string>("open_web_preview");
}

/** Opens the web page of the board (`http://<ip>/`) in the system browser. */
export function openBoardPage(ip: string): Promise<void> {
  if (!isTauri()) {
    window.open(`http://${ip}/`, "_blank");
    return mockCall(undefined);
  }
  return invoke<void>("open_board_page", { ip });
}

export function status(): Promise<Status> {
  if (!hasBackend()) return mockCall(mockStatus);
  return callBackend<Status>("status");
}

// ---- new project (contract: specs/new-project/plan.md) ----

/** A controller the new project can target; `main` ones are shown as cards. */
export interface ControllerOption {
  fqbn: string;
  name: string;
  hint: string;
  main: boolean;
}

/** A ready-made board; picking it sets the controller (fqbn) of the project. */
export interface BoardOption {
  id: string;
  name: string;
  fqbn: string;
  /** A board of the user's own library («моя»). */
  user: boolean;
}

export interface ExampleOption {
  category?: string;
  id: string;
  name: string;
  description: string;
}

export interface NewProjectOptions {
  folder: string;
  default_name: string;
  controllers: ControllerOption[];
  boards: BoardOption[];
  examples: ExampleOption[];
}

/** Arguments of `create_project`; an absent `name` gives the default name. */
export interface CreateProjectArgs {
  name?: string;
  folder?: string;
  fqbn: string;
  board?: string;
  example?: string;
  description?: string;
  host?: string;
  password?: string;
  on_exists?: "open" | "suggested";
}

/** The file of that name is already in the folder; `suggested` is a free name. */
export interface ProjectExists {
  exists: true;
  path: string;
  suggested: string;
}

/** Either the file is taken, or the project was created (or opened) and this is its status. */
export type CreateOutcome = ProjectExists | (Status & { exists: false });

export function isProjectExists(outcome: CreateOutcome): outcome is ProjectExists {
  return outcome.exists === true;
}

const MOCK_FOLDER = "C:\\Users\\user\\Documents\\CrabLogic";

const MOCK_CONTROLLERS: ControllerOption[] = [
  { fqbn: "esp32:esp32:esp32", name: "ESP32", hint: "Wi-Fi и Bluetooth, основной выбор", main: true },
  { fqbn: "esp32:esp32:esp32c3", name: "ESP32-C3", hint: "Компактный, Wi-Fi, мало памяти", main: true },
  { fqbn: "esp32:esp32:esp32s3", name: "ESP32-S3", hint: "Быстрый, больше входов и памяти", main: true },
  { fqbn: "esp32:esp32:esp32c6", name: "ESP32-C6", hint: "Wi-Fi 6, IEEE 802.15.4", main: true },
  { fqbn: "esp32:esp32:esp32s2", name: "ESP32-S2", hint: "USB без Wi-Fi", main: false },
  { fqbn: "esp32:esp32:esp32doit", name: "DOIT DEVKIT V1", hint: "Плата ESP32 DOIT", main: false },
  { fqbn: "esp32:esp32:nodemcu-32s", name: "NodeMCU-32S", hint: "Плата NodeMCU-32S", main: false },
  { fqbn: "esp32:esp32:lolin32", name: "LOLIN32", hint: "Плата LOLIN32", main: false },
];

const MOCK_BOARDS: BoardOption[] = [
  { id: "esp32c3_supermini", name: "ESP32-C3 Super Mini", fqbn: "esp32:esp32:esp32c3", user: false },
  { id: "user_board_1", name: "Плата щита 1", fqbn: "esp32:esp32:esp32s3", user: true },
];

const MOCK_EXAMPLES: ExampleOption[] = [
  { id: "pump", name: "Насос", description: "Насос с уровнем, защитой и таймером" },
  { id: "greenhouse", name: "Теплица", description: "Полив и вентиляция по влажности и температуре" },
];

/** Names taken in the mock folder; «Насос» exists from the start, and so does each created default. */
const mockTaken = new Set<string>(["Насос"]);

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

/** The day and month, «28.11», as the default name uses them. */
function dayMonth(now: Date): string {
  return `${pad2(now.getDate())}.${pad2(now.getMonth() + 1)}`;
}

/** The default name of a new project: «Проект 28.11». */
function defaultProjectName(now: Date): string {
  return `Проект ${dayMonth(now)}`;
}

/** A free name for a taken one: with the date, then with the date and time, then a number. */
function suggestName(typed: string, now: Date): string {
  const hm = `${pad2(now.getHours())}-${pad2(now.getMinutes())}`;
  const day = dayMonth(now);
  const candidates = typed ? [`${typed} ${day}`, `${typed} ${day} ${hm}`] : [`Проект ${day} ${hm}`];
  const free = candidates.find((c) => !mockTaken.has(c));
  return free ?? `${candidates[candidates.length - 1]} 2`;
}

export function newProjectOptions(): Promise<NewProjectOptions> {
  if (!hasBackend()) {
    return mockCall({
      folder: MOCK_FOLDER,
      default_name: defaultProjectName(new Date()),
      controllers: MOCK_CONTROLLERS,
      boards: MOCK_BOARDS,
      examples: MOCK_EXAMPLES,
    });
  }
  return callBackend<NewProjectOptions>("new_project_options");
}

/** Mock create: a taken name asks first; `open` opens it, `suggested` creates under a free name. */
function mockCreate(args: CreateProjectArgs): Promise<CreateOutcome> {
  const folder = args.folder ?? MOCK_FOLDER;
  const typed = args.name?.trim() ?? "";
  const now = new Date();
  let name = typed || defaultProjectName(now);
  const pathOf = (n: string) => `${folder}\\${n}.crab`;
  if (mockTaken.has(name)) {
    if (args.on_exists === "open") {
      mockStatus = { ...mockStatus, path: pathOf(name), name, dirty: false, can_undo: false, can_redo: false };
      resetMockLogic();
      const opened: CreateOutcome = { ...mockStatus, exists: false };
      return mockCall(opened);
    }
    if (args.on_exists !== "suggested") {
      const taken: CreateOutcome = { exists: true, path: pathOf(name), suggested: suggestName(typed, now) };
      return mockCall(taken);
    }
    name = suggestName(typed, now);
  }
  mockTaken.add(name);
  mockStatus = { ...mockStatus, path: pathOf(name), name, dirty: false, can_undo: false, can_redo: false };
  resetMockLogic();
  const created: CreateOutcome = { ...mockStatus, exists: false };
  return mockCall(created);
}

/** Creates a project as a new file in the folder, then opens it; a taken name answers `exists`. */
/** Desktop only: opens another window for a new project (from an example when given). */
export function openNewWindow(example: string | null): Promise<void> {
  return callBackend<void>("new_window", { example });
}

/** Desktop only: what this window was opened for, `null` for an ordinary start. */
export function newRequest(): Promise<{ example: string | null } | null> {
  return callBackend<{ example: string | null } | null>("new_request");
}

export function openExampleCopy(id: string): Promise<Status> {
  return invoke<Status>("open_example_copy", { id });
}

export function createProject(args: CreateProjectArgs): Promise<CreateOutcome> {
  if (!hasBackend()) return mockCreate(args);
  return callBackend<CreateOutcome>("create_project", { args });
}

export function projectTree(): Promise<Tree> {
  if (!hasBackend()) return mockCall({ ...mockProjectTree(), panel_devices: mockPanelDeviceList() });
  return callBackend<Tree>("project_tree");
}

/** Runs commands in order as one undo step; any error restores the project (desktop only). */
export function runCommands(cmds: { name: string; args: unknown }[]): Promise<unknown[]> {
  if (!isTauri()) {
    return (async () => {
      const out: unknown[] = [];
      for (const c of cmds) out.push(await runCommand(c.name, c.args));
      return out;
    })();
  }
  return invoke<unknown[]>("run_commands", { cmds });
}

/** Edits and library queries: the backend runs the shared command set of `crab-ai`. */
export function runCommand(name: string, args: unknown): Promise<unknown> {
  if (!hasBackend()) {
    try {
      const panel = mockPanelRun(name, args);
      if (panel) {
        if (panel.changed) mockEdited();
        return mockCall(panel.result);
      }
      const outcome = mockCommand(name, args);
      if (outcome.changed) mockEdited();
      return mockCall(outcome.result);
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<unknown>("run_command", { name, args });
}

/** The sheets, blocks and links of the logic, with sizes and port positions. */
export function logicView(): Promise<LogicView> {
  if (!hasBackend()) return mockCall(mockLogicView());
  return callBackend<LogicView>("logic_view");
}

/** Keys (SSIDs) remembered on this computer for the parameter `param` of the block type `kind`. */
export function savedKeys(kind: string, param: string): Promise<string[]> {
  if (!hasBackend()) return mockCall([]);
  return callBackend<string[]>("saved_keys", { kind, param });
}

/** The value remembered for `key` (e.g. a password of an SSID), or null when there is none. */
export function savedValue(kind: string, param: string, key: string): Promise<string | null> {
  if (!hasBackend()) return mockCall(null);
  return callBackend<string | null>("saved_value", { kind, param, key });
}

/** Properties of one block: its parameters with current values. */
export function blockInfo(id: string): Promise<BlockInfo> {
  if (!hasBackend()) return mockCall(mockBlockInfo(id));
  return callBackend<BlockInfo>("block_info", { id });
}

/** The library: every block type that can be added to the logic. */
/** UARTs, Modbus, radio and display blocks of the tree; one undo step. */
export function busEdit(edit: BusEdit): Promise<void> {
  if (!hasBackend()) {
    mockCommand("bus_edit", edit);
    mockEdited();
    return mockCall(undefined);
  }
  return callBackend<void>("bus_edit", { edit });
}

/** Turns a network service on or off, or adds an MQTT topic; one undo step. */
export function serviceEdit(edit: ServiceEdit): Promise<void> {
  if (!hasBackend()) {
    mockCommand("service_edit", edit);
    mockEdited();
    return mockCall(undefined);
  }
  return callBackend<void>("service_edit", { edit });
}

/** Arrays and structures; returns the id of a block put on a sheet. */
export function dataEdit(edit: DataEdit): Promise<string | null> {
  if (!hasBackend()) {
    const { result } = mockCommand("data_edit", edit);
    mockEdited();
    return mockCall(result as string | null);
  }
  return callBackend<string | null>("data_edit", { edit });
}

/** Names, flags, order and deletion of the sheets; undone like any edit. */
export function sheetEdit(edit: SheetEdit): Promise<Status> {
  if (!hasBackend()) {
    mockCommand("sheet_edit", edit);
    mockEdited();
    return mockCall(mockStatus);
  }
  return callBackend<Status>("sheet_edit", { edit });
}

// ---- library panel as in the egui editor (crab-tauri/src/libview.rs) ----

export interface LibItem {
  type: string;
  name: string;
  /** Short symbol (`TON`) when it differs from the name. */
  symbol?: string;
  description: string;
}

export interface LibGroup {
  group: string;
  items: LibItem[];
}

export interface UserFolder {
  /** `Набор/Папка`; a top folder is a pack or a section. */
  path: string;
  /** Version of a pack (a top folder with `pack.toml`). */
  version?: number;
}

export interface UserBlock {
  type: string;
  name: string;
  description: string;
  /** Folder of the block, `""` — the root. */
  group: string;
}

export interface LibraryView {
  builtin: LibGroup[];
  user: { folders: UserFolder[]; blocks: UserBlock[] };
}

export type UserLibEdit =
  | { action: "create_folder"; parent: string; name: string }
  | { action: "rename_folder"; path: string; name: string }
  | { action: "delete_folder"; path: string }
  | { action: "delete_block"; kind: string }
  | { action: "move_block"; kind: string; folder: string };

/** The library as in egui: built-in groups sorted by name, and the user tree. */
export function libraryView(): Promise<LibraryView> {
  if (!hasBackend()) {
    const groups = new Map<string, LibItem[]>();
    for (const item of mockLibrary()) {
      // Inputs and outputs come from the tag tree, as in the app.
      if (item.group === "Входы и выходы") continue;
      const list = groups.get(item.group) ?? [];
      list.push({ type: item.type, name: item.name, description: item.description });
      groups.set(item.group, list);
    }
    const builtin = [...groups]
      .sort(([a], [b]) => a.localeCompare(b, "ru"))
      .map(([group, items]) => ({ group, items }));
    return mockCall({ builtin, user: { folders: [], blocks: [] } });
  }
  return callBackend<LibraryView>("library_view");
}

/** A change of the user library; the new view comes back. */
/** Saves a block of «Блоки проекта» into the user library. */
export function projectBlockSave(kind: string): Promise<void> {
  if (!isTauri()) return Promise.reject(new Error("Сохранение блока в библиотеку — только в приложении"));
  return invoke<void>("project_block_save", { kind });
}

export function userLibraryEdit(edit: UserLibEdit): Promise<LibraryView> {
  if (!isTauri()) return Promise.reject(new Error("Пользовательские блоки — только в приложении"));
  return invoke<LibraryView>("user_library_edit", { edit });
}

export function listBlockTypes(): Promise<LibraryItem[]> {
  return runCommand("list_block_types", {}) as Promise<LibraryItem[]>;
}

// ---- check, build, upload (contract: specs/tauri-ui/logic-api.md, task 9) ----

/** One diagnostic of the check; `message` is the raw field of the shared command set. */
export interface CheckItem {
  text: string;
  block?: string;
  sheet?: number;
}

export interface CheckResult {
  errors: CheckItem[];
  warnings: CheckItem[];
}

interface RawCheckItem {
  text?: string;
  message?: string;
  block?: string;
  sheet?: number;
}

interface RawCheckResult {
  errors?: RawCheckItem[];
  warnings?: RawCheckItem[];
}

function normalizeItem(raw: RawCheckItem): CheckItem {
  const item: CheckItem = { text: raw.text ?? raw.message ?? "" };
  if (raw.block) item.block = raw.block;
  if (raw.sheet != null) item.sheet = raw.sheet;
  return item;
}

function normalizeCheck(raw: RawCheckResult): CheckResult {
  return {
    errors: (raw.errors ?? []).map(normalizeItem),
    warnings: (raw.warnings ?? []).map(normalizeItem),
  };
}

export interface BuildModule {
  sheet: number;
  name: string;
  wasm_bytes: number;
  needs: unknown;
}

export interface BuildResult {
  modules: BuildModule[];
}

export interface PortInfo {
  name: string;
  label: string;
}

export type JobKind = "upload" | "flash";
export type JobState = "running" | "ok" | "error";

export interface JobEvent {
  kind: JobKind;
  state: JobState;
  text: string;
  phase?: string | null;
  percent?: number | null;
}

const MOCK_BUSY_TEXT = "Уже идёт заливка";
let mockJobBusy = false;
const mockJobListeners = new Set<(job: JobEvent) => void>();

function emitMockJob(job: JobEvent): void {
  for (const cb of mockJobListeners) cb(job);
}

/** Mock job: running steps, then one ok, over about two seconds, as the backend emits them. */
function runMockJob(kind: JobKind, label: string): Promise<Record<string, never>> {
  if (mockJobBusy) return Promise.reject(new Error(MOCK_BUSY_TEXT));
  mockJobBusy = true;
  const steps: [number, string, string, number | null][] = [
    [0, "Проверка ядра", "check", null],
    [600, "Заливка ядра", "kernel", 45],
    [1300, "Заливка модулей", "modules", 75],
  ];
  for (const [delay, text, phase, percent] of steps) {
    setTimeout(() => emitMockJob({ kind, state: "running", text, phase, percent }), delay);
  }
  setTimeout(() => {
    mockJobBusy = false;
    emitMockJob({ kind, state: "ok", text: `${label}: готово`, percent: 100 });
  }, 2000);
  return mockCall({});
}

/** Mock diagnostics: one error on block `low` and one warning, as the pump example has. */
const MOCK_CHECK: CheckResult = {
  errors: [{ text: "Блок «low»: порог не подключён к источнику", block: "low", sheet: 1 }],
  warnings: [{ text: "Блок «delay»: задержка 0 мс, фронт не нужен" }],
};

/** Check of the logic: errors and warnings, as the check command of the shared set answers. */
export function checkProject(): Promise<CheckResult> {
  if (!hasBackend()) return mockCall({ errors: [...MOCK_CHECK.errors], warnings: [...MOCK_CHECK.warnings] });
  return callBackend<RawCheckResult>("check_project").then(normalizeCheck);
}

/** Builds the sheets as WASM modules; rejects with the build error text. */
export function buildModules(): Promise<BuildResult> {
  if (!hasBackend()) {
    return mockCall({
      modules: [
        { sheet: 1, name: "pump", wasm_bytes: 4312, needs: [] },
        { sheet: 2, name: "alarms", wasm_bytes: 1870, needs: [] },
      ],
    });
  }
  return callBackend<BuildResult>("build_modules");
}

/** Serial ports (and their labels) that can take the board. */
export function listPorts(): Promise<PortInfo[]> {
  if (isServer()) return mockCall([]);
  if (!isTauri()) {
    return mockCall([
      { name: "COM5", label: "COM5 — USB-SERIAL CH340" },
      { name: "COM10", label: "COM10 — USB JTAG/serial" },
    ]);
  }
  return invoke<PortInfo[]>("list_ports");
}

/** Uploads the modules to the board; returns at once, progress comes as `job` events. */
export function otaPreparationAvailable(host: string | null): Promise<boolean> {
  if (!isTauri()) return Promise.resolve(false);
  return invoke<boolean>("ota_preparation_available", { host });
}

export function upload(port: string | null, debug: boolean, forceMaster = false, prepareOta = false): Promise<unknown> {
  if (!isTauri()) {
    void port;
    void debug;
    return runMockJob("upload", "Заливка модулей");
  }
  return invoke<unknown>("upload", { port, debug, forceMaster, prepareOta });
}

/** Flashes the master firmware; returns at once, progress comes as `job` events. */
export function flashMaster(port: string | null): Promise<unknown> {
  if (!isTauri()) {
    void port;
    return runMockJob("flash", "Прошивка мастера");
  }
  return invoke<unknown>("flash_master", { port });
}

/** Subscribes to the `job` events; the result unsubscribes. */
export function onJob(cb: (job: JobEvent) => void): () => void {
  if (!isTauri()) {
    mockJobListeners.add(cb);
    return () => {
      mockJobListeners.delete(cb);
    };
  }
  const unlisten = listen<JobEvent>("job", (e) => cb(e.payload));
  return () => {
    void unlisten.then((stop) => stop());
  };
}

// ---- panel sheets (contract: specs/tauri-ui/panel-api.md) ----

/** Kind of a sheet of the panel: by its SheetId and place in the document. */
export type PanelSheetKind = "title" | "power" | "control" | "free" | "table";

export interface PageSize {
  w: number;
  h: number;
}

export interface PanelSheetInfo {
  index: number;
  title: string;
  kind: PanelSheetKind;
  /** Sheet id such as `P1` or `C1`; absent for the title and tables. */
  id?: string;
  /** Sheet id for commands, such as `power:0`; null for the title and tables. */
  sheet_id?: string | null;
}

/** The sheets of the panel document, with the format and language chosen in its settings. */
export interface PanelSheets {
  format: string;
  lang: string;
  page: PageSize;
  sheets: PanelSheetInfo[];
  /** Number of errors of the panel check. */
  errors: number;
}

export type TextAlign = "left" | "center" | "right";

/** One drawing operation; units are quarter millimetres, y down, from the top left corner. */
export type SheetOp =
  | { op: "line"; points: [number, number][]; width: number; dashed: boolean; rgb: string }
  | { op: "rect"; x: number; y: number; w: number; h: number; width: number; rgb: string }
  | { op: "circle"; x: number; y: number; r: number; width: number; rgb: string }
  | { op: "dot"; x: number; y: number; r: number; rgb: string }
  | {
      op: "text";
      x: number;
      y: number;
      text: string;
      size: number;
      align: TextAlign;
      bold: boolean;
      /** Quarter turns counter-clockwise, 0..3 (each 90°); the text runs along the turn. */
      turn: number;
      rgb: string;
    };

export type SheetItemKind = "symbol" | "wire" | "label" | "bus" | "line_row" | "point";

/** A selectable piece of a sheet: `ops` are indices into the sheet's `ops`. */
export interface SheetItem {
  kind: SheetItemKind;
  /** Device id, for a symbol or a line row. */
  device?: string;
  /** Wire key (`K1:2>M1:L1`) or label key (`label:…`). */
  key?: string;
  /** Drawing view of a symbol, such as `power` or `control`. */
  view?: string;
  /** Index of a break point (kind point). */
  index?: number;
  /** Label (`label:` or `text:` key): quarter turns by hand, 0..3 (each 90°). */
  turn?: number;
  /** Label: font size set by hand, 0 as drawn. */
  size?: number;
  /** Label: font size the text is drawn at now. */
  drawn_size?: number;
  ops: number[];
  /** x, y, width, height of the item on the sheet. */
  bbox: [number, number, number, number];
}

export interface PanelSheet {
  index: number;
  title: string;
  page: PageSize;
  /** Frame and title block, drawn before the other ops. */
  frame: SheetOp[];
  ops: SheetOp[];
  items: SheetItem[];
}

/** The sheets of the panel document: format, language, sheet list and error count. */
export function panelSheets(): Promise<PanelSheets> {
  if (!hasBackend()) return mockCall(mockPanelSheets());
  return callBackend<PanelSheets>("panel_sheets");
}

/** One sheet of the panel document with its drawing and items. */
export function panelSheet(index: number): Promise<PanelSheet> {
  if (!hasBackend()) {
    try {
      return mockCall(mockPanelSheet(index));
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<PanelSheet>("panel_sheet", { index });
}

/**
 * What is under a point of a sheet (`panel_hit`), in page units (quarter millimetres).
 * The variant is the `what` field; the press of a drag decides by it.
 */
export type PanelHit =
  | { what: "port"; device: string; port: string; x: number; y: number }
  | { what: "point"; key: string; index: number; x: number; y: number }
  | { what: "label"; key: string }
  | { what: "text"; id: number }
  | { what: "symbol"; device: string; view: string; key: string }
  | { what: "wire"; key: string }
  | { what: "bus"; index: number; k: number; key: string }
  | { what: "bus_end"; index: number; k: number; to: number }
  | { what: "line_row"; device: string; key: string }
  | { what: "ref"; sheet: string };

/** A layout edit of a sheet (`panel_layout_edit`); distances and positions in millimetres. */
export type PanelLayoutEdit =
  | { kind: "move"; key: string; dx: number; dy: number }
  /** Adds a break point to a wire at (x, y); the backend picks its place in the wire's order. */
  | { kind: "add_point"; index: number; key: string; x: number; y: number }
  /** Moves break point `point` of a wire to (x, y). */
  | { kind: "move_point"; key: string; point: number; x: number; y: number }
  /** Removes break point `point` of a wire. */
  | { kind: "remove_point"; key: string; point: number }
  /** Removes all break points of a wire. */
  | { kind: "reset"; key: string }
  /** Moves several items by one shift (page units, as `move`); the arrow keys send it. */
  | { kind: "move_many"; keys: string[]; dx: number; dy: number }
  /** Carries a supply line on to sheet `to` (null: automatically); `k` null means all lines of the sheet. */
  | { kind: "bus_to"; index: number; k: number | null; to: number | null }
  /** Carries a supply line device (`L2.1`) on to sheet `to` (null: automatically). */
  | { kind: "line_to"; device: string; to: number | null }
  /** Sets a label's (`label:…` or `text:N`) quarter turns, 0..3 (each 90°), and font size (0 as drawn); its offset stays. */
  | { kind: "label_style"; key: string; turn: number; size: number };

export interface PaletteItem {
  /** Id for `panel_drop`, such as `breaker/whole`. */
  id: string;
  name: string;
  /** Drawing of the element in its own units, `w` by `h`. */
  preview: { w: number; h: number; ops: SheetOp[] };
}

export interface PaletteGroup {
  group: string;
  items: PaletteItem[];
}

export interface PanelDropArgs {
  palette_id: string;
  /** Index of the sheet the element is dropped on. */
  index: number;
  /** Page units (quarter millimetres). */
  x: number;
  y: number;
}

/** What is under a point of sheet `index`, or null. `tol` is a tolerance in page units. */
/** The element under a point of a sheet; `shift` as held: a contact table and a free text need it. */
export function panelHit(index: number, x: number, y: number, tol: number, shift = false): Promise<PanelHit | null> {
  if (!hasBackend()) return mockCall(mockPanelHit(index, x, y, tol));
  return callBackend<PanelHit | null>("panel_hit", { index, x, y, tol, shift });
}

/**
 * Connects terminal `from` (`K1:A1`) to what the release point `x, y` (page units) means on sheet
 * `index`: another terminal, a supply line or nothing. Rejects with a message when it cannot connect.
 */
export function panelConnect(index: number, from: string, x: number, y: number, tol: number): Promise<unknown> {
  if (!hasBackend()) return mockCall(mockPanelConnect());
  return callBackend<unknown>("panel_connect", { index, from, x, y, tol });
}

/** The palette of the panel: elements grouped as in the egui palette. */
export function panelPalette(): Promise<PaletteGroup[]> {
  if (!hasBackend()) return mockCall(mockPanelPalette());
  return callBackend<PaletteGroup[]>("panel_palette");
}

/** Drops a new element of the palette on a sheet; the answer is the id of the new device. */
export function panelDrop(args: PanelDropArgs): Promise<{ id: string }> {
  if (!hasBackend()) {
    try {
      return mockCall(mockPanelDrop(args));
    } catch (e) {
      return Promise.reject(e);
    }
  }
  // Tauri expects the command arguments in camelCase.
  return callBackend<{ id: string }>("panel_drop", {
    paletteId: args.palette_id,
    index: args.index,
    x: args.x,
    y: args.y,
  });
}

/**
 * Pastes copies of devices on sheet `index`, shifted by (dx, dy) from the originals on the same sheet
 * (page units). The copies are not connected; the answer is their new designations.
 */
export function panelPaste(devices: string[], index: number, dx: number, dy: number): Promise<string[]> {
  if (!hasBackend()) return mockCall(mockPanelPaste());
  return callBackend<string[]>("panel_paste", { devices, index, dx, dy });
}

/** A move of a symbol, label or text, or a break point / reset of a wire of the layout. */
export function panelLayoutEdit(edit: PanelLayoutEdit): Promise<unknown> {
  if (!hasBackend()) {
    try {
      return mockCall(mockPanelLayoutEdit(edit));
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<unknown>("panel_layout_edit", { edit });
}

export type PanelSheetEdit = { kind: "add_free" } | { kind: "delete_free"; index: number };

export function panelSheetEdit(edit: PanelSheetEdit): Promise<unknown> {
  if (!hasBackend()) return Promise.resolve();
  return callBackend<unknown>("panel_sheet_edit", { edit });
}

/**
 * The devices and wires inside a rubber-band frame of sheet `index` (page units, any corner order).
 * The frame is drawn with the left button over empty sheet area.
 */
export function panelGroup(
  index: number,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
): Promise<{ devices: string[]; wires: string[] }> {
  if (!hasBackend()) return mockCall(mockPanelGroup(index, x0, y0, x1, y1));
  return callBackend<{ devices: string[]; wires: string[] }>("panel_group", { index, x0, y0, x1, y1 });
}

/** Deletes a wire: a manual one is removed, an automatic one is cut. */
export function panelDeleteWire(key: string): Promise<unknown> {
  if (!hasBackend()) {
    try {
      return mockCall(mockPanelDelete(key));
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<unknown>("panel_delete_wire", { key });
}

// ---- simulation (contract: specs/tauri-ui/sim-api.md) ----

/** How a port is set by hand: a switch, a number or a text. */
export type SimEdit = "bool" | "number" | "text";

/** One output of the simulation; `edit` absent means the schematic computes it. */
export interface SimPort {
  changing?: boolean;
  pulseTimes?: number[];
  value: boolean | number | string;
  edit?: SimEdit;
  /** A simulation override that can be released. */
  forced?: boolean;
  /** Shown in the tooltip, such as «Пин 34: отсчёты АЦП». */
  hint?: string;
  /** Set when a bool output flips often: about this many hertz. */
  hz?: number;
  min?: number;
  max?: number;
  int?: boolean;
}

/** The state of the simulation, sent about ten times a second and after every command. */
export interface SimFrame {
  running: boolean;
  time_ms: number;
  speed: number;
  /** Errors and messages, the last 50. */
  notes: string[];
  /** Outputs keyed `block.port`. */
  ports: Record<string, SimPort>;
}

export type SimAction = "run" | "pause" | "step" | "reset";

/** Starts the simulation of the open project; rejects with the build error text. */
export function simStart(): Promise<SimFrame> {
  if (!hasBackend()) return mockCall(mockSimStart(mockLogicView()));
  return callBackend<SimFrame>("sim_start");
}

export function simStop(): Promise<void> {
  if (!hasBackend()) {
    mockSimStop();
    return mockCall(undefined);
  }
  return callBackend<void>("sim_stop");
}

/** Run, pause, one step of `stepMs` milliseconds, or reset of the time. */
export function simControl(action: SimAction, stepMs?: number): Promise<void> {
  if (!hasBackend()) {
    try {
      mockSimEngine().control(action, stepMs);
      return mockCall(undefined);
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<void>("sim_control", { action, stepMs });
}

export function simSpeed(speed: number): Promise<void> {
  if (!hasBackend()) {
    try {
      mockSimEngine().setSpeed(speed);
      return mockCall(undefined);
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<void>("sim_speed", { speed });
}

/** Sets an output that is set by hand; rejects when the port is computed by the schematic. */
export function simSet(port: string, value: boolean | number | string | null): Promise<void> {
  if (!hasBackend()) {
    try {
      if (value !== null) mockSimEngine().set(port, value);
      return mockCall(undefined);
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<void>("sim_set", { port, value });
}

/** After an edit of the schematic: the simulation is rebuilt, the values set by hand stay. */
export function simSync(): Promise<void> {
  if (!hasBackend()) {
    try {
      mockSimEngine().sync(mockLogicView());
      return mockCall(undefined);
    } catch (e) {
      return Promise.reject(e);
    }
  }
  return callBackend<void>("sim_sync");
}

/** Subscribes to the `sim` events; the result unsubscribes. */
export function onSim(cb: (frame: SimFrame) => void): () => void {
  if (isServer()) return subscribeServerEvent<SimFrame>("sim", cb);
  if (!isTauri()) return mockSimSubscribe(cb);
  const unlisten = listen<SimFrame>("sim", (e) => cb(e.payload));
  return () => {
    void unlisten.then((stop) => stop());
  };
}

// ---- debug (live values of the board over USB) ----

/** One port of the board: its live value, and whether a hand force holds it. */
export interface DebugPort {
  integer?: boolean;
  changing?: boolean;
  hz?: number;
  /** Buffered transitions in the performance.now() clock domain. */
  pulseTimes?: number[];
  value: unknown;
  forced: boolean;
}

/** One timestamped signal sample for buffered playback on the canvas. */
export interface DebugSample {
  /** Milliseconds since session start. */
  t: number;
  v: boolean | number;
}

/** Fresh history samples delivered alongside a debug frame. */
export interface DebugTimeline {
  now_ms: number;
  delay_ms: number;
  samples: Record<string, DebugSample[]>;
}

/** One line of the diagnostics table; `warn` is drawn in the warning colour. */
export interface DiagRow {
  label: string;
  value: string;
  hint: string | null;
  warn: boolean;
}

/** The cycle and memory figures of the board, ready to draw (`crab-tauri/src/diag.rs`). */
export interface DiagInfo {
  /** Master firmware version, when reported by the board. */
  master_version?: string | null;
  /** Current UART baud rate, when reported by the host. */
  baud_rate?: number | null;
  /** Time since board boot, already formatted by the host; absent on older firmware. */
  uptime?: string | null;
  rows: DiagRow[];
  sheets: { sheet: number; last: string; max: string }[];
  modules: { name: string; mem: string; code: string; wasm: string; mode: string | null }[];
  stacks: { task: string; left: number; warn: boolean }[];
}

/** One row of the values window: an input, a variable or an array element of the project. */
export interface DebugValue {
  /** Entry of the debug table; what `debugSetValue` addresses. */
  index: number;
  /** `inputs`, `vars` or `array:<name>`. */
  group: string;
  label: string;
  ty: "bool" | "int" | "float" | "other";
  value: unknown;
  forced: boolean;
  /** A variable: its value may be written once, not only forced. */
  can_set: boolean;
}

/** A string variable of the project with its value (null until the board tells). */
export interface DebugText {
  label: string;
  value: string | null;
}

/** The state of the debug link, sent after every command and about ten times a second. */
export interface DebugFrame {
  connected: boolean;
  online: boolean;
  status: string;
  needs_password: boolean;
  /** Connected, but the modules on the board differ from the schema: upload them. */
  stale: boolean;
  firmware_mismatch?: { board: string; bundled: string } | null;
  safe_mode?: { bad_boots: number; trip?: string | null } | null;
  text_debug_unavailable?: boolean;
  watch_mask?: boolean;
  /** Cycle and memory figures; null while the board has not told. */
  diag: DiagInfo | null;
  /** Inputs, variables and array elements with live values. */
  values: DebugValue[];
  texts: DebugText[];
  /** How many ports are forced now. */
  forced: number;
  /** Network address of the board, once it has one; null while it has none. */
  address: string | null;
  /** Live values keyed `block.port`. */
  ports: Record<string, DebugPort>;
  /** Fresh timestamped samples for smooth buffered playback on the canvas. */
  timeline?: DebugTimeline;
}

/** Connects to the board on `link` (a port name, null for the default); rejects with the error text. */
export function debugConnect(link: string | null): Promise<DebugFrame> {
  if (!isTauri()) {
    void link;
    return mockCall<DebugFrame>({
      connected: true,
      online: false,
      status: "Демо: плата не подключена",
      needs_password: false,
      stale: false,
      diag: null,
      values: [],
      texts: [],
      forced: 0,
      address: null,
      ports: {},
    });
  }
  return invoke<DebugFrame>("debug_connect", { link });
}

export function debugDisconnect(): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("debug_disconnect");
}

/** Forces a port of the board to a value; the board keeps it until released. */
export function debugSet(port: string, value: unknown): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("debug_set", { port, value });
}

/** Writes a variable once (`set`), forces a row (`force`) or releases it (`release`). */
export function debugSetValue(index: number, mode: "set" | "force" | "release", value?: boolean | number): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("debug_set_value", { index, mode, value: value ?? null });
}

/** Starts the maxima of the cycle time counting anew on the board. */
export function debugResetStats(): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("debug_reset_stats");
}

/** Releases the force of one port, or of all ports when `port` is null. */
export function debugRelease(port: string | null): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("debug_release", { port });
}

/** Subscribes to the `debug` events; the result unsubscribes. */
export function onDebug(cb: (frame: DebugFrame) => void): () => void {
  if (!isTauri()) return () => {};
  const unlisten = listen<DebugFrame>("debug", (e) => cb(e.payload));
  return () => {
    void unlisten.then((stop) => stop());
  };
}

/** Subscribes to `project-changed`, sent when a web page or the canvas changed the project. */
export function onProjectChanged(cb: () => void): () => void {
  if (isServer()) return subscribeServerEvent("project-changed", () => cb());
  if (!isTauri()) return () => {};
  const unlisten = listen("project-changed", () => cb());
  return () => {
    void unlisten.then((stop) => stop());
  };
}

// ---- port monitor ----

export interface MonitorEvent {
  connected: boolean;
  status: string;
  lines: string[];
  note?: string | null;
}

export function monitorStart(port: string | null, baud: number): Promise<MonitorEvent> {
  if (!isTauri()) {
    return mockCall({
      connected: true,
      status: `${port ?? "COM1"}: Подключено`,
      lines: [],
      note: `подключено к ${port ?? "COM1"}, ${baud} бод`,
    });
  }
  return invoke<MonitorEvent>("monitor_start", { port, baud });
}

export function monitorStop(): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("monitor_stop");
}

export function monitorSend(data: string): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("monitor_send", { data });
}

export function onMonitor(cb: (ev: MonitorEvent) => void): () => void {
  if (!isTauri()) return () => {};
  const unlisten = listen<MonitorEvent>("monitor", (e) => cb(e.payload));
  return () => {
    void unlisten.then((stop) => stop());
  };
}

// ---- editor & project settings ----

export const PERIODS_MS = [1, 2, 5, 10] as const;

export const EDITOR_LANGUAGES = [
  { code: "ru", nativeName: "Русский" },
  { code: "en", nativeName: "English" },
  { code: "zh", nativeName: "中文" },
  { code: "es", nativeName: "Español" },
  { code: "hi", nativeName: "हिन्दी" },
  { code: "bn", nativeName: "বাংলা" },
] as const;

export interface EditorSettings {
  autosave_minutes: number;
  wamrc_path: string;
  language: string;
}

export interface ProjectSettings {
  fqbn: string;
  model: string | null;
  port: string | null;
  host: string | null;
  password: string;
  /** Allow the network without a password («Разрешить сеть без пароля»). */
  open_network: boolean;
  mqtt_ota_enabled: boolean;
  mqtt_service_enabled: boolean;
  retain_settle_s: number;
  retain_period_s: number;
  period_ms: number;
}

let mockEditorSettings: EditorSettings = {
  autosave_minutes: 2,
  wamrc_path: "",
  language: "ru",
};

let mockProjectSettings: ProjectSettings = {
  fqbn: "esp32:esp32:esp32",
  model: null,
  port: null,
  host: null,
  password: "",
  open_network: false,
  mqtt_ota_enabled: false,
  mqtt_service_enabled: false,
  retain_settle_s: 5,
  retain_period_s: 600,
  period_ms: 10,
};

/** Consent to anonymous statistics: "unknown" until the user answers. */
export type TelemetryConsent = "unknown" | "yes" | "no";

export function telemetryConsent(): Promise<TelemetryConsent> {
  if (!isTauri()) return mockCall("no");
  return invoke<TelemetryConsent>("telemetry_consent");
}

export function telemetrySetConsent(yes: boolean): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("telemetry_set_consent", { yes });
}

/** What would be sent, as JSON. */
export function telemetryPreview(): Promise<unknown> {
  if (!isTauri()) return mockCall({});
  return invoke<unknown>("telemetry_preview");
}

export function editorSettings(): Promise<EditorSettings> {
  if (!hasBackend()) return mockCall({ ...mockEditorSettings });
  return callBackend<EditorSettings>("editor_settings");
}

export function saveEditorSettings(settings: EditorSettings): Promise<EditorSettings> {
  if (!hasBackend()) {
    mockEditorSettings = {
      autosave_minutes: Math.max(0, Math.min(240, Math.round(settings.autosave_minutes))),
      wamrc_path: settings.wamrc_path.trim(),
      language: settings.language.trim() || "ru",
    };
    return mockCall({ ...mockEditorSettings });
  }
  return callBackend<EditorSettings>("save_editor_settings", { settings });
}

export function pickWamrcFile(): Promise<string | null> {
  if (!isTauri()) return mockCall(null);
  return invoke<string | null>("pick_wamrc_file");
}

export type ProjectFileAssociation = "current" | "missing" | "other" | "unavailable";

export function projectFileAssociation(): Promise<ProjectFileAssociation> {
  if (!isTauri()) return mockCall("unavailable");
  return invoke<ProjectFileAssociation>("project_file_association");
}

export function registerFileAssoc(): Promise<void> {
  if (!isTauri()) return mockCall(undefined);
  return invoke<void>("register_file_assoc");
}

export function isFullscreen(): Promise<boolean> {
  if (!isTauri()) return mockCall(typeof document !== "undefined" && document.fullscreenElement != null);
  return invoke<boolean>("is_fullscreen");
}

export function toggleFullscreen(): Promise<boolean> {
  if (!isTauri()) {
    if (typeof document === "undefined") return mockCall(false);
    if (document.fullscreenElement) {
      return document.exitFullscreen().then(() => false).catch(() => false);
    }
    return document.documentElement.requestFullscreen().then(() => true).catch(() => false);
  }
  return invoke<boolean>("toggle_fullscreen");
}

export function projectSettings(): Promise<ProjectSettings> {
  if (!hasBackend()) return mockCall({ ...mockProjectSettings });
  return callBackend<ProjectSettings>("project_settings");
}

/** Writes the network key of the project into the board on `port` over USB (null: the only USB port). */
export function writeNetKey(port: string | null): Promise<string> {
  if (!isTauri()) return mockCall("Ключ записан (проверка без платы)");
  return invoke<string>("write_net_key", { port });
}

export function saveProjectSettings(settings: ProjectSettings): Promise<Status> {
  if (!hasBackend()) {
    mockProjectSettings = { ...settings };
    mockEdited();
    return mockCall(mockStatus);
  }
  return callBackend<Status>("save_project_settings", { settings });
}

export function logicCopy(ids: string[]): Promise<string> {
  if (!hasBackend()) return mockCall(JSON.stringify({ ids }));
  return callBackend<string>("logic_copy", { ids });
}

export function logicPaste(text: string, sheet: number, x: number, y: number): Promise<string[]> {
  if (!hasBackend()) return mockCall([]);
  return callBackend<string[]>("logic_paste", { text, sheet, x, y });
}

// ---- user boards editor ----

export type PinFunction = "din" | "dout" | "pwm" | "adc" | "dac";

export interface BoardPin {
  gpio: number;
  name: string;
  note: string;
  busy?: string | null;
  functions?: PinFunction[] | null;
}

export interface BoardInfo {
  id: string;
  name: string;
  chip: string;
  fqbn: string;
  version?: number;
}

export interface BoardDevice {
  id: string;
  kind: string;
  name: string;
  description?: string;
  channels?: string[];
  [key: string]: unknown;
}

export interface BoardDef {
  board: BoardInfo;
  pin?: BoardPin[];
  expander_pin?: unknown[];
  device?: BoardDevice[];
}

export interface BoardRecord {
  def: BoardDef;
  docs: string;
  dir: string;
}

export interface BoardSummary {
  id: string;
  name: string;
  chip: string;
  fqbn: string;
}

export interface ChipPinOption {
  gpio: number;
  note: string;
  functions: PinFunction[];
}

let mockUserBoards: BoardRecord[] = [];

export function boardList(): Promise<BoardSummary[]> {
  if (!hasBackend()) {
    return mockCall(
      mockUserBoards.map((r) => ({
        id: r.def.board.id,
        name: r.def.board.name,
        chip: r.def.board.chip,
        fqbn: r.def.board.fqbn,
      })),
    );
  }
  return callBackend<BoardSummary[]>("board_list");
}

export function boardGet(id: string): Promise<BoardRecord> {
  if (!hasBackend()) {
    const found = mockUserBoards.find((r) => r.def.board.id === id);
    return found ? mockCall(structuredClone(found)) : Promise.reject(new Error(`плата «${id}» не найдена`));
  }
  return callBackend<BoardRecord>("board_get", { id });
}

export function boardChipPins(chip: string): Promise<ChipPinOption[]> {
  if (!hasBackend()) {
    return mockCall([
      { gpio: 2, note: "", functions: ["din", "dout", "pwm", "adc"] },
      { gpio: 4, note: "", functions: ["din", "dout", "pwm", "adc"] },
      { gpio: 5, note: "", functions: ["din", "dout", "pwm"] },
      { gpio: 14, note: "", functions: ["din", "dout", "pwm"] },
      { gpio: 18, note: "", functions: ["din", "dout", "pwm"] },
      { gpio: 19, note: "", functions: ["din", "dout", "pwm"] },
      { gpio: 25, note: "", functions: ["din", "dout", "pwm", "adc", "dac"] },
      { gpio: 26, note: "", functions: ["din", "dout", "pwm", "adc", "dac"] },
      { gpio: 27, note: "", functions: ["din", "dout", "pwm", "adc"] },
      { gpio: 32, note: "", functions: ["din", "dout", "pwm", "adc"] },
      { gpio: 33, note: "", functions: ["din", "dout", "pwm", "adc"] },
      { gpio: 34, note: "только вход", functions: ["din", "adc"] },
      { gpio: 35, note: "только вход", functions: ["din", "adc"] },
    ]);
  }
  return callBackend<ChipPinOption[]>("board_chip_pins", { chip });
}

export function boardSave(def: BoardDef, docs = ""): Promise<string> {
  if (!isTauri()) {
    const dir = `user_library/boards/${def.board.id}`;
    mockUserBoards = [
      ...mockUserBoards.filter((r) => r.def.board.id !== def.board.id),
      { def: structuredClone(def), docs, dir },
    ];
    return mockCall(dir);
  }
  return invoke<string>("board_save", { def, docs });
}

export function boardDelete(id: string): Promise<void> {
  if (!isTauri()) {
    mockUserBoards = mockUserBoards.filter((r) => r.def.board.id !== id);
    return mockCall(undefined);
  }
  return invoke<void>("board_delete", { id });
}

/** One page of the built-in help (the Markdown of `help/*.md`). */
export interface HelpPage {
  id: string;
  title: string;
}

const MOCK_HELP_PAGES: HelpPage[] = [
  { id: "quickstart", title: "Быстрый старт" },
  { id: "news", title: "Что нового" },
];

export function helpPages(): Promise<HelpPage[]> {
  if (!hasBackend()) return mockCall(MOCK_HELP_PAGES.map((p) => ({ ...p })));
  return callBackend<HelpPage[]>("help_pages");
}

export function helpPage(id: string): Promise<string> {
  if (!hasBackend()) {
    return mockCall(`# ${MOCK_HELP_PAGES.find((p) => p.id === id)?.title ?? id}\n\nСправка открывается в приложении.`);
  }
  return callBackend<string>("help_page", { id });
}

// Temporary overrides belong to a hardware debug session, not to project data.
export interface DebugParam {
  name: string;
  label: string;
  kind: "bool" | "int" | "float" | "duration";
  min: number | null;
  max: number | null;
  default_value: boolean | number;
  value: boolean | number;
  overridden: boolean;
}

export interface DebugParams {
  session_id: string;
  params: DebugParam[];
}

export function debugParams(block: string): Promise<DebugParams> {
  return callBackend<DebugParams>("debug_params", { block });
}

export function debugSetParam(sessionId: string, block: string, param: string, value: boolean | number | null) {
  return callBackend<Pick<DebugParam, "value" | "overridden">>("debug_set_param", { sessionId, block, param, value });
}
