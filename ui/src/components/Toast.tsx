import { useEffect, useRef, useState } from "react";

export interface ToastProps {
  text: string;
  onClose: () => void;
  /** Time on screen, in milliseconds. */
  duration?: number;
}

/**
 * A short message in the corner that hides itself, used for failed jobs.
 * It stays while the mouse is over it or its text is selected, so the text can be copied.
 */
export function Toast({ text, onClose, duration = 5000 }: ToastProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [hovered, setHovered] = useState(false);
  const [selected, setSelected] = useState(false);
  const paused = hovered || selected;

  useEffect(() => {
    const onSelection = () => {
      const sel = window.getSelection();
      setSelected(!!sel && !sel.isCollapsed && !!ref.current && sel.containsNode(ref.current, true));
    };
    document.addEventListener("selectionchange", onSelection);
    return () => document.removeEventListener("selectionchange", onSelection);
  }, []);

  useEffect(() => {
    if (paused) return;
    const timer = setTimeout(onClose, duration);
    return () => clearTimeout(timer);
  }, [text, onClose, duration, paused]);

  return (
    <div
      ref={ref}
      role="alert"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className="fixed bottom-10 right-4 z-50 flex max-w-sm items-start gap-3 rounded-xl border border-destructive/40 bg-popover px-4 py-3 text-sm text-popover-foreground shadow-md"
    >
      <span className="min-w-0 flex-1 break-words">{text}</span>
      <button
        type="button"
        onClick={onClose}
        aria-label="Закрыть"
        className="shrink-0 rounded px-1 text-muted-foreground hover:text-foreground"
      >
        ×
      </button>
    </div>
  );
}
