import { type DragEvent, type ReactNode } from "react";
import { ChevronDown, ChevronRight, Plus } from "lucide-react";
import { cn } from "@/lib/utils";
import { NestedSidebarSections, useFoldedGroup } from "./collapseGroups";

// Rows and groups of the left panel tree, by the rules of CLAUDE.md («Оформление левой панели»,
// «Размеры боковых панелей»): a flat row coloured by its type (orange when not used), a folding group
// with a small «+» after its title.
/** Tailwind colour class of a value type; the colours are set in src/theme/apply.ts. */
export function typeClass(ty: string): string {
  switch (ty) {
    case "bool":
      return "text-type-bool";
    case "int":
      return "text-type-int";
    case "float":
      return "text-type-float";
    case "string":
      return "text-type-string";
    default:
      return "text-foreground";
  }
}

/**
 * A row of a tag or a variable: name in the colour of its type, the pin or type on the right,
 * the name turns orange when it is not placed or not used. Drag puts it on a sheet; click finds it,
 * double click opens its settings, right click opens the menu.
 */
export function TreeRow({
  name,
  ty,
  detail,
  detailWarn = false,
  variable = false,
  missing,
  missingTitle,
  onDragStart,
  onClick,
  onDoubleClick,
  onContextMenu,
  title,
  action,
}: {
  name: string;
  ty: string;
  detail: string;
  /** The detail is a problem (a tag with no pin): orange. */
  detailWarn?: boolean;
  variable?: boolean;
  missing: boolean;
  missingTitle: string;
  onDragStart?: (e: DragEvent<HTMLDivElement>) => void;
  onClick?: () => void;
  onDoubleClick: () => void;
  onContextMenu: (x: number, y: number) => void;
  title?: string;
  action?: ReactNode;
}) {
  return (
    <div
      role="button"
      tabIndex={0}
      draggable={onDragStart !== undefined}
      title={
        title ??
        "Щелчок — найти на листе, двойной щелчок — свойства, перетащите на лист (с Shift у переменной — запись)"
      }
      onDragStart={onDragStart}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onKeyDown={(e) => {
        if (e.key === "Enter") (onClick ?? onDoubleClick)();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onContextMenu(e.clientX, e.clientY);
      }}
      className="flex cursor-default items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs outline-none hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring"
    >
      {variable && missing && <span title={missingTitle} className="size-1.5 shrink-0 rounded-full bg-(--md-warning)" />}
      <span
        className={cn("min-w-0 flex-1 truncate", missing && !variable ? "text-[var(--md-warning)]" : typeClass(ty))}
        title={missing ? `${name}: ${missingTitle}` : name}
      >
        {name}
      </span>
      <span className={cn("shrink-0 text-[11px]", detailWarn ? "text-[var(--md-warning)]" : variable ? typeClass(ty) : "text-muted-foreground")}>
        {detail}
      </span>
      {action}
    </div>
  );
}

/**
 * A folding group: a header with a small «+» right after the title when the group can grow and
 * the count on the right. A top folder of the tree is a card of its own (`card`, as the groups of
 * the library); a group inside it is a flat header (no card in a card).
 */
export function SubGroup({
  title,
  count,
  addTitle,
  onAdd,
  expandOnAdd = false,
  sectionId = title,
  defaultOpen = true,
  card = false,
  action,
  children,
}: {
  title: string;
  count?: number;
  addTitle?: string;
  onAdd?: (x: number, y: number) => void;
  expandOnAdd?: boolean;
  /** Separate identically named siblings with a stable model identifier. */
  sectionId?: string;
  defaultOpen?: boolean;
  card?: boolean;
  /** A small button after the title (settings of the group). */
  action?: ReactNode;
  children: ReactNode;
}) {
  const { open, toggle } = useFoldedGroup(defaultOpen, sectionId);
  return (
    <div
      className={
        card
          ? "rounded-[4px] border border-border bg-card text-card-foreground"
          : // a group inside a card: a thin line between the groups
            "border-t border-border/60 first:border-t-0"
      }
    >
      <div className={cn("flex items-center gap-1", card ? "px-2.5 py-1" : "px-1 py-0.5")}>
        <button
          type="button"
          aria-expanded={open}
          onClick={toggle}
          className="flex min-w-0 items-center gap-1 rounded-[4px] text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          {open ? (
            <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
          )}
          <span className="truncate text-xs font-medium text-muted-foreground">{title}</span>
        </button>
        {onAdd && addTitle && (
          <button
            type="button"
            aria-label={addTitle}
            title={addTitle}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              if (expandOnAdd && !open) toggle();
              onAdd(r.left, r.bottom);
            }}
            className="inline-flex size-5 shrink-0 items-center justify-center rounded-[4px] text-muted-foreground hover:bg-accent hover:text-foreground"
          >
            <Plus className="size-3.5" />
          </button>
        )}
        {action}
        {count !== undefined && <span className="ml-auto text-[11px] text-muted-foreground">{count}</span>}
      </div>
      {/* the rows of a nested group hang on a guide line under its arrow */}
      {open && (
        <div className={card ? "px-1.5 pb-1.5 pt-0" : "mb-1 ml-[11px] border-l border-border/70 pl-1.5"}>
          <NestedSidebarSections id={sectionId}>{children}</NestedSidebarSections>
        </div>
      )}
    </div>
  );
}

/** «Пусто» / «нет» of an empty group. */
export function Empty({ text = "Пусто" }: { text?: string }) {
  return <div className="px-2 py-0.5 text-xs text-muted-foreground">{text}</div>;
}
