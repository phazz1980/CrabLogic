import * as React from "react";
import { cn } from "@/lib/utils";

export interface TooltipProps {
  /** Text shown on hover and keyboard focus. */
  content: string;
  children: React.ReactElement;
  className?: string;
  /** Which edge of the trigger the tooltip lines up with; `start`/`end` keep it inside the window
   * for buttons near the left or right edge. */
  align?: "start" | "center" | "end";
}

/**
 * Small CSS-only tooltip. It shows below the trigger on hover and focus.
 * The trigger is wrapped in an inline-flex span so disabled buttons still get the hover.
 * While hidden it is not laid out at all, so a tooltip near the edge never makes the page scroll.
 */
export function Tooltip({ content, children, className, align = "center" }: TooltipProps) {
  return (
    <span className={cn("group/tip relative inline-flex", className)}>
      {children}
      {content && <span
        role="tooltip"
        className={cn(
          "pointer-events-none absolute top-full z-50 mt-1.5 hidden whitespace-nowrap rounded-md bg-inverse-surface px-2 py-1 text-xs text-inverse-on-surface shadow-md group-hover/tip:block group-focus-within/tip:block",
          align === "end" ? "right-0" : align === "start" ? "left-0" : "left-1/2 -translate-x-1/2",
        )}
      >
        {content}
      </span>}
    </span>
  );
}
