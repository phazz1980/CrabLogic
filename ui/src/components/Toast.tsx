import { useEffect } from "react";

export interface ToastProps {
  text: string;
  onClose: () => void;
  /** Time on screen, in milliseconds. */
  duration?: number;
}

/** A short message in the corner that hides itself, used for failed jobs. */
export function Toast({ text, onClose, duration = 5000 }: ToastProps) {
  useEffect(() => {
    const timer = setTimeout(onClose, duration);
    return () => clearTimeout(timer);
  }, [text, onClose, duration]);

  return (
    <div
      role="alert"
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
