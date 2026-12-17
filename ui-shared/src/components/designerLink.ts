// The web constructor in the frame and the editor's panels around it: the panels hold the view
// switches («Правка», width, theme), dynamic page properties, and widget list, communicating via
// `crab-designer` and universal `cl` v2 postMessage protocols.

export type Width = string;

export interface PaletteItem {
  key: string;
  name: string;
}

export interface WidgetTagDef {
  key: string;
  label: string;
  type: "bool" | "number" | "string";
  optional?: boolean;
}

export interface WidgetPropDef {
  key: string;
  label: string;
  type: "text" | "number" | "bool" | "select" | "color" | "password";
  default?: unknown;
  min?: number;
  max?: number;
  step?: number | "any";
  placeholder?: string;
  hint?: string;
  options?: { value: string; label: string }[];
}

export interface WidgetManifest {
  type: string;
  title: string;
  description: string;
  aliases?: string[];
  icon: string;
  iconSvg: string;
  defaultLayer?: number;
  size: { w: number; h: number };
  minSize?: { w: number; h: number };
  phoneFull?: boolean;
  tags: WidgetTagDef[];
  props: WidgetPropDef[];
}

export interface PagePropOption {
  value: string;
  label: string;
}

export interface PagePropDef {
  key: string;
  label: string;
  type: "text" | "password" | "bool" | "color" | "number" | "select";
  default?: unknown;
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
  hint?: string;
  options?: PagePropOption[];
}

export interface ViewModeDef {
  id: string;
  label: string;
  width: number;
  iconSvg: string;
}

export interface DashboardSchema {
  apiVersion: number;
  formatVersion: number;
  grid?: { cols: number; rows: number; cell: number };
  widgets: WidgetManifest[];
  pageProps: PagePropDef[];
  viewModes: ViewModeDef[];
}

export interface DesignerView {
  edit: boolean;
  width: Width;
  theme: "light" | "dark";
  /** The palette the page in the frame offers (the screens: widgets or menu items). */
  palette: { title: string; items: PaletteItem[] } | null;
  /** The display shown in the screen constructor. */
  display: string | null;
  /** Self-describing schema exported by CrabDashbord (widgets, pageProps, viewModes). */
  schema: DashboardSchema | null;
  /** Latest exported panel state from CrabDashbord. */
  panel: Record<string, unknown> | null;
  /** Canonical manifest type of the widget whose properties dialog is open. */
  widgetHelp: string | null;
}

let view: DesignerView = {
  edit: true,
  width: "",
  theme: "light",
  palette: null,
  display: null,
  schema: null,
  panel: null,
  widgetHelp: null,
};
let target: (() => Window | null | undefined) | null = null;
const listeners = new Set<() => void>();

/** The frame's window, set by `WebFrame` while the constructor is shown. */
export function setDesignerTarget(get: (() => Window | null | undefined) | null): void {
  target = get;
}

// The widget the constructor must open at (its page or screen), asked before the view switches.
let wanted: string | null = null;
export const wantWidget = (id: string | null) => {
  wanted = id;
};
export const wantedWidget = () => wanted;

/** Sends a message to the constructor in CrabLogic format, if it is shown. */
export function sendToDesigner(message: Record<string, unknown>): void {
  target?.()?.postMessage({ type: "crab-designer", ...message }, "*");
}

let saveId = 0;

/** Flush web edits and wait for the project backend before unmounting its frame. */
export function flushWebDesigner(): Promise<void> {
  const frame = target?.();
  if (!frame) return Promise.resolve();
  const id = ++saveId;
  return new Promise<void>((resolve, reject) => {
    const cleanup = () => {
      clearTimeout(timer);
      window.removeEventListener("message", receive);
    };
    const receive = (event: MessageEvent) => {
      const msg = event.data;
      if (event.source !== frame || msg?.type !== "crab-web-saved" || msg.id !== id) return;
      cleanup();
      if (msg.ok === true) resolve();
      else reject(new Error(typeof msg.error === "string" ? msg.error : "Веб-виджеты не сохранены."));
    };
    const timer = setTimeout(() => {
      cleanup();
      reject(new Error("Конструктор не подтвердил сохранение веб-виджетов."));
    }, 8000);
    window.addEventListener("message", receive);
    frame.postMessage({ type: "crab-designer", flushSave: id }, "*");
  });
}

/** Sends a universal `cl` protocol message to the embedded constructor, if it is shown. */
export function sendClMessage(message: Record<string, unknown>): void {
  target?.()?.postMessage(message, "*");
}

export function designerView(): DesignerView {
  return view;
}

/** Changes the view switches and tells the frame. */
export function setDesignerView(next: Partial<Pick<DesignerView, "edit" | "width" | "theme">>): void {
  view = { ...view, ...next };
  const patch: Record<string, unknown> = { edit: view.edit, width: view.width };
  if (next.theme !== undefined) patch.theme = view.theme;
  sendToDesigner(patch);
  sendClMessage({ cl: "view", ...patch });
  notify();
}

/** What the page in the frame reported: its palette, display, schema, panel, or view state. */
export function setFromDesigner(
  next: Partial<Pick<DesignerView, "palette" | "display" | "schema" | "panel" | "theme" | "width" | "edit" | "widgetHelp">>,
): void {
  view = { ...view, ...next };
  notify();
}

function notify(): void {
  for (const l of listeners) l();
}

export function onDesignerView(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Text of a drag from the widget list: a new widget of a type, or an unplaced widget by id. */
export const widgetDragText = (type: string) => `type:${type}`;

// A drag from the panels into the frame: the frame is another document and gets no drag events,
// so the editor lays a catcher over it while a drag is on and sends the drop point.
let dragText: string | null = null;
const dragListeners = new Set<() => void>();

/** Starts a drag of `text` (a widget type or id) from a panel; ends by itself on drop or cancel. */
export function startPanelDrag(text: string): void {
  dragText = text;
  for (const l of dragListeners) l();
  const end = () => {
    window.removeEventListener("dragend", end, true);
    window.removeEventListener("drop", end, true);
    // after the catcher has read the drop
    setTimeout(() => {
      dragText = null;
      for (const l of dragListeners) l();
    });
  };
  window.addEventListener("dragend", end, true);
  window.addEventListener("drop", end, true);
}

export function panelDragText(): string | null {
  return dragText;
}

export function onPanelDrag(listener: () => void): () => void {
  dragListeners.add(listener);
  return () => {
    dragListeners.delete(listener);
  };
}
