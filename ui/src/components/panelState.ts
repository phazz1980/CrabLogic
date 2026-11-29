/**
 * State of an auto-hiding side panel. Pure: the component feeds it DOM events and runs the
 * timers the state asks for, so the timing rules can be tested without a browser.
 */

/** Hover over the strip for this long opens the panel. */
export const OPEN_DELAY_MS = 150;
/** After the pointer leaves the open panel, it closes this long later. */
export const CLOSE_DELAY_MS = 400;

/** The timer the component should run: none, open after a hover, or close after a leave. */
export type PanelTimer = "none" | "open" | "close";

export interface PanelState {
  /** Docked (always visible, takes its width) or collapsed to a strip. */
  pinned: boolean;
  /** Unpinned only: the overlay is shown. */
  open: boolean;
  /** The pointer is over the strip or the overlay. */
  pointerIn: boolean;
  /** Keyboard focus is inside the panel (including its popups). */
  focusIn: boolean;
  /** A drag is in progress (it may have started in the panel). */
  dragging: boolean;
  timer: PanelTimer;
}

export type PanelEvent =
  | { type: "hover-enter" }
  | { type: "hover-leave" }
  /** The timer the state asked for has run out. */
  | { type: "timeout" }
  | { type: "focus-in" }
  | { type: "focus-out" }
  | { type: "drag-start" }
  | { type: "drag-end" }
  | { type: "esc" }
  /** A click or press outside the panel (for example in the centre area). */
  | { type: "outside-click" }
  | { type: "pin" }
  | { type: "unpin" }
  /** Another part of the app asks to show this panel (for example its properties). */
  | { type: "request" };

export function initialPanelState(pinned: boolean): PanelState {
  return { pinned, open: false, pointerIn: false, focusIn: false, dragging: false, timer: "none" };
}

/** Moves the state on one event. Returns the same object when nothing changes. */
export function panelReducer(state: PanelState, event: PanelEvent): PanelState {
  switch (event.type) {
    case "hover-enter": {
      const next = { ...state, pointerIn: true };
      if (next.pinned || next.dragging) return withPointer(state, next);
      if (next.timer === "close") return { ...next, timer: "none" };
      if (!next.open) return { ...next, timer: "open" };
      return next;
    }

    case "hover-leave": {
      const next = { ...state, pointerIn: false };
      if (next.pinned) return withPointer(state, next);
      if (next.timer === "open") return { ...next, timer: "none" };
      if (next.open && !next.focusIn && !next.dragging) return { ...next, timer: "close" };
      return next;
    }

    case "timeout": {
      if (state.timer === "open") {
        return { ...state, open: state.pinned ? state.open : true, timer: "none" };
      }
      if (state.timer === "close") {
        const stay = state.pointerIn || state.focusIn || state.dragging;
        return { ...state, open: stay, timer: "none" };
      }
      return state;
    }

    case "focus-in": {
      if (state.focusIn && state.timer !== "close") return state;
      return { ...state, focusIn: true, timer: state.timer === "close" ? "none" : state.timer };
    }

    case "focus-out": {
      const next = { ...state, focusIn: false };
      if (next.pinned || !next.open || next.pointerIn || next.dragging) return next;
      return { ...next, timer: "close" };
    }

    case "drag-start": {
      if (state.pinned) return { ...state, dragging: true };
      return { ...state, dragging: true, open: false, timer: "none" };
    }

    case "drag-end":
      return state.dragging ? { ...state, dragging: false } : state;

    case "esc":
    case "outside-click": {
      if (state.pinned || !state.open) return state;
      return { ...state, open: false, timer: "none" };
    }

    case "pin":
      return { ...state, pinned: true, open: false, timer: "none" };

    case "unpin":
      return { ...state, pinned: false, open: false, timer: "none" };

    case "request": {
      if (state.pinned || state.open) return state;
      return { ...state, open: true, timer: "none" };
    }
  }
}

/** Keeps the old object when only the pointer flag would change on a pinned or dragged panel. */
function withPointer(previous: PanelState, next: PanelState): PanelState {
  return previous.pointerIn === next.pointerIn ? previous : next;
}
