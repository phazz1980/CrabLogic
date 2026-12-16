import { useEffect, useRef } from "react";
import { Plus } from "lucide-react";
import type { SheetInfo } from "@crab/shared/api";
import { cn } from "@/lib/utils";
import { tabLabel } from "@crab/shared/logic/sheets";

/** Attribute of a tab: a block dropped on it moves to that sheet (LogicCanvas). */
export const SHEET_TAB_ATTR = "data-sheet-tab";

export interface SheetTabsProps {
  numbers: number[];
  infos: SheetInfo[];
  current: number;
  /** The tab a dragged block is over: highlighted as a drop target. */
  dropTarget: number | null;
  onSelect: (sheet: number) => void;
  /** Double click: the window of the sheet. */
  onEdit: (sheet: number) => void;
  /** Right click: the menu of the sheet, at the mouse. */
  onMenu: (sheet: number, x: number, y: number) => void;
  onAdd: () => void;
}

/** The sheets as tabs above the canvas, as pages of a browser. */
export function SheetTabs({ numbers, infos, current, dropTarget, onSelect, onEdit, onMenu, onAdd }: SheetTabsProps) {
  const strip = useRef<HTMLDivElement>(null);

  // The current tab is always in sight, also after «+» or a search on another sheet.
  useEffect(() => {
    strip.current
      ?.querySelector<HTMLElement>(`[${SHEET_TAB_ATTR}="${current}"]`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [current, numbers.length]);

  return (
    <div className="flex h-8 shrink-0 items-end border-b border-[var(--md-outline-variant)] bg-[var(--md-surface-container)] pl-1">
      <div
        ref={strip}
        role="tablist"
        aria-label="Платы"
        className="flex min-w-0 items-end gap-0.5 overflow-x-auto [scrollbar-width:none]"
        onWheel={(e) => {
          // A plain wheel scrolls the tabs sideways, as in a browser.
          if (strip.current && e.deltaY !== 0) strip.current.scrollLeft += e.deltaY;
        }}
      >
        {numbers.map((n) => {
          const info = infos.find((s) => s.number === n);
          const active = n === current;
          const hint = [
            `Плата ${n}${info?.name ? ` — ${info.name}` : ""}`,
            info?.comment,
            info?.background ? "Фоновая задача · ядро 0" : undefined,
            info?.disabled ? "Плата отключена" : undefined,
            "Двойной щелчок — название и комментарий; правый щелчок — меню",
          ]
            .filter(Boolean)
            .join("\n");
          return (
            <button
              key={n}
              type="button"
              role="tab"
              aria-selected={active}
              title={hint}
              {...{ [SHEET_TAB_ATTR]: n }}
              className={cn(
                "flex h-7 max-w-48 shrink-0 items-center gap-1.5 rounded-t-[4px] border border-b-0 px-3 text-xs",
                active
                  ? "border-[var(--md-outline-variant)] bg-[var(--md-surface)] font-semibold text-[var(--md-on-surface)]"
                  : "border-transparent text-[var(--md-on-surface-variant)] hover:bg-[var(--md-surface-container-high)]",
                dropTarget === n && "ring-2 ring-inset ring-[var(--md-primary)]",
              )}
              onClick={() => onSelect(n)}
              onDoubleClick={() => onEdit(n)}
              onContextMenu={(e) => {
                e.preventDefault();
                onMenu(n, e.clientX, e.clientY);
              }}
            >
              {info?.background && (
                <span aria-label="Фоновая задача" className="size-2 shrink-0 rounded-full bg-violet-500" />
              )}
              <span className={cn("truncate", info?.disabled && "line-through opacity-60")}>
                {tabLabel(n, info)}
              </span>
            </button>
          );
        })}
      </div>
      <button
        type="button"
        aria-label="Добавить плату"
        title="Добавить плату"
        className="mb-0.5 ml-1 flex size-6 shrink-0 items-center justify-center rounded text-[var(--md-on-surface-variant)] hover:bg-[var(--md-surface-container-high)] hover:text-[var(--md-on-surface)] [&_svg]:size-4"
        onClick={onAdd}
      >
        <Plus />
      </button>
    </div>
  );
}
