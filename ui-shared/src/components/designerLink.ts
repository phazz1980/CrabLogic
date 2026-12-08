// The web constructor in the frame and the editor's panels around it: the panels hold the view
// switches («Правка», width) and the widget list, the frame gets them as `crab-designer` messages.

export type Width = "" | "768" | "390";

export interface PaletteItem {
  key: string;
  name: string;
}

export interface DesignerView {
  edit: boolean;
  width: Width;
  /** The palette the page in the frame offers (the screens: widgets or menu items). */
  palette: { title: string; items: PaletteItem[] } | null;
  /** The display shown in the screen constructor. */
  display: string | null;
}

let view: DesignerView = { edit: true, width: "", palette: null, display: null };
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

/** Sends a message to the constructor, if it is shown. */
export function sendToDesigner(message: Record<string, unknown>): void {
  target?.()?.postMessage({ type: "crab-designer", ...message }, "*");
}

export function designerView(): DesignerView {
  return view;
}

/** Changes the view switches and tells the frame. */
export function setDesignerView(next: Partial<Pick<DesignerView, "edit" | "width">>): void {
  view = { ...view, ...next };
  sendToDesigner({ edit: view.edit, width: view.width });
  notify();
}

/** What the page in the frame reported: its palette, its display. */
export function setFromDesigner(next: Partial<Pick<DesignerView, "palette" | "display">>): void {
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
