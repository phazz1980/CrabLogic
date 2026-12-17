import { useEffect, useRef, type ReactNode, type SyntheticEvent } from "react";

const PANEL_CONTROL = 'button, a[href], input, select, textarea, [role="button"], [role="checkbox"], [contenteditable="true"]';
const PANEL_NAV = '[data-debug-panel-nav], [role="tab"], summary';

export function DebugReadPanel({ active, dim = true, children }: { active: boolean; dim?: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = ref.current;
    if (!active || !root) return;
    const disabled = new Set<HTMLElement>();
    const sync = () => {
      for (const element of root.querySelectorAll<HTMLElement>(PANEL_CONTROL)) {
        if (!element.closest(PANEL_NAV) && !element.inert) {
          element.inert = true;
          element.dataset.debugDisabled = "";
          disabled.add(element);
        }
      }
      for (const element of disabled) {
        if (!root.contains(element) || element.closest(PANEL_NAV)) {
          element.inert = false;
          delete element.dataset.debugDisabled;
          disabled.delete(element);
        }
      }
    };
    sync();
    const observer = new MutationObserver(sync);
    observer.observe(root, { childList: true, subtree: true });
    return () => {
      observer.disconnect();
      for (const element of disabled) {
        element.inert = false;
        delete element.dataset.debugDisabled;
      }
    };
  }, [active]);

  const suppress = (event: SyntheticEvent) => {
    if (!active) return;
    const target = event.target instanceof Element ? event.target : null;
    if (event.type === "click" && target?.closest(PANEL_NAV)) return;
    // Leave wheel, scrolling, text selection and approved panel navigation alone.
    event.stopPropagation();
    if (event.type !== "dblclick") event.preventDefault();
  };

  return (
    <div
      ref={ref}
      className="contents"
      data-debug-read-panel={active ? (dim ? "" : "undimmed") : undefined}
      onClickCapture={suppress}
      onDoubleClickCapture={suppress}
      onContextMenuCapture={suppress}
      onDragStartCapture={suppress}
    >
      {children}
    </div>
  );
}

/** Removes inactive chrome from keyboard focus and pointer input, without changing layout. */
export function DebugMuted({ active, children }: { active: boolean; children: ReactNode }) {
  const props = active ? { inert: "", "data-debug-muted": "" } : {};
  return <div className="contents" {...props}>{children}</div>;
}
