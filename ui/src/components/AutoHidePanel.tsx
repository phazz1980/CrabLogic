import { useEffect, useReducer, useRef, type DragEvent, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, Pin, PinOff } from "lucide-react";
import { cn } from "@/lib/utils";
import { CLOSE_DELAY_MS, OPEN_DELAY_MS, initialPanelState, panelReducer } from "@crab/shared/components/panelState";

/** Width of the collapsed strip, in pixels. */
const STRIP_WIDTH = 28;

/** Whether focus on `el` means the user is working in the panel: typing or choosing from a list. */
export function holdsFocus(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  if (el.isContentEditable) return true;
  if (el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement) return true;
  if (el instanceof HTMLInputElement) {
    return !["button", "checkbox", "radio", "submit", "reset", "range"].includes(el.type);
  }
  const role = el.getAttribute("role");
  return role === "combobox" || role === "listbox" || role === "menu" || role === "textbox";
}

/** Popups launched from the panel are portalled out of it; a click or Esc in them is not outside. */
const POPUP_SELECTOR = '[role="listbox"], [role="menu"], [role="dialog"], [data-radix-popper-content-wrapper]';

export interface AutoHidePanelProps {
  side: "left" | "right";
  /** Header title; also the caption of the collapsed strip. */
  title: string;
  /** Docked width in pixels; the overlay has the same width. */
  width: number;
  pinned: boolean;
  onPinnedChange: (pinned: boolean) => void;
  /** Changes when another part of the app asks to show the panel. */
  openRequest?: number;
  /** A column before the content (the view switcher), `LEAD_WIDTH` wide; it hides with the panel. */
  lead?: ReactNode;
  /** Optional header replacement (e.g. tabs placed directly in the header row). */
  headerContent?: ReactNode;
  headerActions?: ReactNode;
  children: ReactNode;
}

/** Width of the `lead` column (NavRail `w-10`). */
const LEAD_WIDTH = 40;

/**
 * A side panel that is either docked (pinned) or collapsed to a strip at its edge. Unpinned, it
 * opens as an overlay above the centre area on hover or click, and closes by its own rules
 * (see panelState.ts).
 */
export function AutoHidePanel({
  side,
  title,
  width,
  pinned,
  onPinnedChange,
  openRequest = 0,
  lead,
  headerContent,
  headerActions,
  children,
}: AutoHidePanelProps) {
  const full = width + (lead ? LEAD_WIDTH : 0);
  const [state, dispatch] = useReducer(panelReducer, pinned, initialPanelState);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const lastRequest = useRef(openRequest);

  // The parent owns the pin state; the machine follows it.
  useEffect(() => {
    dispatch({ type: pinned ? "pin" : "unpin" });
  }, [pinned]);

  // Another part of the app asked to show the panel.
  useEffect(() => {
    if (openRequest === lastRequest.current) return;
    lastRequest.current = openRequest;
    dispatch({ type: "request" });
  }, [openRequest]);

  // The timers the state asks for.
  useEffect(() => {
    if (state.timer === "none") return;
    const id = window.setTimeout(
      () => dispatch({ type: "timeout" }),
      state.timer === "open" ? OPEN_DELAY_MS : CLOSE_DELAY_MS,
    );
    return () => window.clearTimeout(id);
  }, [state.timer]);

  // A drag ends on the window even when its source is hidden and gets no dragend.
  useEffect(() => {
    if (!state.dragging) return;
    const end = () => dispatch({ type: "drag-end" });
    window.addEventListener("dragend", end);
    window.addEventListener("drop", end);
    return () => {
      window.removeEventListener("dragend", end);
      window.removeEventListener("drop", end);
    };
  }, [state.dragging]);

  // While the overlay is open: Esc and a press outside close it.
  const overlayOpen = !state.pinned && state.open;
  useEffect(() => {
    if (!overlayOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      const target = e.target as Element | null;
      if (target?.closest?.(POPUP_SELECTOR)) return; // Esc closes the popup first
      dispatch({ type: "esc" });
    };
    const onPress = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (target && wrapperRef.current?.contains(target)) return;
      if ((target as Element | null)?.closest?.(POPUP_SELECTOR)) return;
      dispatch({ type: "outside-click" });
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPress, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onPress, true);
    };
  }, [overlayOpen]);

  const label = pinned ? "Открепить панель" : "Закрепить панель";
  const edgeClass = side === "left" ? "left-0 border-r" : "right-0 border-l";
  const hiddenShift = side === "left" ? "-translate-x-2" : "translate-x-2";

  const onDragStart = (e: DragEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement;
    // Text selection drags inside a field do not count.
    if (target.tagName === "INPUT" || target.tagName === "TEXTAREA") return;
    dispatch({ type: "drag-start" });
  };

  const pinButton = (
    <button
      type="button"
      data-debug-panel-nav
      aria-pressed={pinned}
      aria-label={label}
      title={label}
      onClick={() => onPinnedChange(!pinned)}
      className="inline-flex size-6 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
    >
      {pinned ? <Pin className="size-3.5" /> : <PinOff className="size-3.5" />}
    </button>
  );

  return (
    <div
      ref={wrapperRef}
      className="relative flex min-h-0 shrink-0"
      style={{ width: pinned ? full : STRIP_WIDTH }}
      onMouseEnter={() => dispatch({ type: "hover-enter" })}
      onMouseLeave={() => dispatch({ type: "hover-leave" })}
      onFocus={(e) => {
        // Only a field being typed in (or a list) keeps the panel open; a focused button —
        // the strip that opened it, a row clicked — must not stop it from closing.
        if (holdsFocus(e.target)) dispatch({ type: "focus-in" });
      }}
      onBlur={() => dispatch({ type: "focus-out" })}
      onDragStart={onDragStart}
      onDragEnd={() => dispatch({ type: "drag-end" })}
    >
      <aside
        style={{ width: full }}
        aria-label={title}
        className={cn(
          "flex min-h-0 border-border",
          side === "left" ? "border-r" : "border-l",
          pinned
            ? "relative w-full bg-background/60"
            : cn(
                "absolute inset-y-0 z-40 bg-background shadow-xl transition-[opacity,transform,visibility] duration-150 ease-out motion-reduce:transition-none",
                edgeClass,
                state.open ? "visible opacity-100" : cn("pointer-events-none invisible opacity-0", hiddenShift),
              ),
        )}
      >
        {lead}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div className="flex items-center gap-2 border-b border-border px-3 py-2">
            {headerContent ? (
              <div className="min-w-0 flex-1">{headerContent}</div>
            ) : (
              <span className="min-w-0 flex-1 truncate text-sm font-medium">{title}</span>
            )}
            {headerActions}
            {pinButton}
          </div>
          {children}
        </div>
      </aside>

      {!pinned && (
        <button
          type="button"
          aria-label={`Открыть панель «${title}»`}
          data-debug-panel-nav
          aria-expanded={state.open}
          onClick={() => dispatch({ type: "request" })}
          className={cn(
            "flex h-full w-full flex-col items-center gap-3 bg-background/60 py-3 text-muted-foreground outline-none hover:bg-accent/60 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring",
            side === "left" ? "border-r border-border" : "border-l border-border",
          )}
        >
          {side === "left" ? <ChevronRight className="size-4 shrink-0" /> : <ChevronLeft className="size-4 shrink-0" />}
          <span className="text-xs font-medium [writing-mode:vertical-rl]">{title}</span>
        </button>
      )}
    </div>
  );
}
