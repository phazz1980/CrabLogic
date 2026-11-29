import { useEffect, useRef } from "react";
import { cn } from "@/lib/utils";

export interface MenuItem {
  label: string;
  onSelect: () => void;
  /** Shown in the destructive colour, for an action that removes something. */
  danger?: boolean;
}

export interface ContextMenuProps {
  /** Top-left corner in viewport pixels. */
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
}

/** Small popup menu: closes on a click outside, on Escape, or after an item is chosen. */
export function ContextMenu({ x, y, items, onClose }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  return (
    <div
      ref={ref}
      role="menu"
      className="fixed z-50 min-w-44 rounded-md border border-border bg-popover p-1 text-sm text-popover-foreground shadow-md"
      style={{ left: x, top: y }}
    >
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            item.onSelect();
          }}
          className={cn(
            "flex w-full items-center rounded-sm px-2 py-1.5 text-left outline-none hover:bg-accent focus-visible:bg-accent",
            item.danger && "text-destructive",
          )}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}
