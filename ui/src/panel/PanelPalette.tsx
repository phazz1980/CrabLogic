import { createElement, useEffect, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import * as api from "@crab/shared/api";
import type { PaletteGroup, PaletteItem } from "@crab/shared/api";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { PALETTE_DRAG_TYPE } from "@crab/shared/panel/geometry";
import { opToSvg } from "@crab/shared/panel/ops";

export const TEXT_PALETTE_ID = "text/new";

/** The drawing of an element, as a small paper tile. */
function Preview({ item }: { item: PaletteItem }) {
  const { w, h, ops } = item.preview;
  return (
    <svg
      viewBox={`0 0 ${w} ${h}`}
      width={34}
      height={34}
      className="shrink-0 rounded-sm bg-white"
      aria-hidden
    >
      {ops.map((op, i) => {
        const shape = opToSvg(op);
        return createElement(shape.tag, { key: i, ...shape.props }, shape.text);
      })}
    </svg>
  );
}

/** One row of the palette: dragged onto a sheet, it places the element there. */
function PaletteRow({ item }: { item: PaletteItem }) {
  return (
    <div
      role="button"
      tabIndex={0}
      draggable
      title={`Перетащите «${item.name}» на лист`}
      onDragStart={(e) => {
        e.dataTransfer.setData(PALETTE_DRAG_TYPE, item.id);
        e.dataTransfer.setData("text/plain", item.id);
        e.dataTransfer.effectAllowed = "copy";
      }}
      className="flex cursor-grab items-center gap-1.5 rounded px-1.5 py-0.5 text-[11px] leading-tight hover:bg-accent/60 active:cursor-grabbing"
    >
      <span className="flex size-9 shrink-0 items-center justify-center">
        <Preview item={item} />
      </span>
      <span className="min-w-0 truncate">{item.name}</span>
    </div>
  );
}

/** A palette group as its own card, folded at start as in egui. */
function PaletteGroupView({ group, defaultOpen = false }: { group: PaletteGroup; defaultOpen?: boolean }) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <Card className="shadow-none">
      <CardHeader className="p-0">
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
          className="flex w-full items-center gap-1 rounded-md px-2 py-0.5 text-left outline-none hover:bg-accent/40 focus-visible:ring-2 focus-visible:ring-ring"
        >
          {open ? (
            <ChevronDown className="size-3 shrink-0 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3 shrink-0 text-muted-foreground" />
          )}
          <CardTitle className="min-w-0 flex-1 truncate text-[11px] font-medium text-muted-foreground">
            {group.group}
          </CardTitle>
          <span className="text-[10px] text-muted-foreground">{group.items.length}</span>
        </button>
      </CardHeader>
      {open && (
        <CardContent className="space-y-0 px-1 pb-1 pt-0">
          {group.items.map((item) => (
            <PaletteRow key={item.id} item={item} />
          ))}
        </CardContent>
      )}
    </Card>
  );
}

/** The palette «Элементы» of the panel mode, folded at start with its groups. */
export function PanelPalette() {
  const [groups, setGroups] = useState<PaletteGroup[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api.panelPalette().then(
      (next) => {
        if (!cancelled) setGroups(next);
      },
      (e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      cancelled = true;
    };
  }, []);

  const count = groups.reduce((sum, g) => sum + g.items.length, 0);

  return (
    <Card className="shadow-none">
      <CardHeader className="p-0">
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
          className="flex w-full items-center gap-1 rounded-md px-2 py-0.5 text-left outline-none hover:bg-accent/40 focus-visible:ring-2 focus-visible:ring-ring"
        >
          {open ? (
            <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
          )}
          <CardTitle className="min-w-0 flex-1 truncate text-xs font-medium text-muted-foreground">
            Элементы
          </CardTitle>
          <span className="text-[10px] text-muted-foreground">{count}</span>
        </button>
      </CardHeader>
      {open && (
        <CardContent className="space-y-1 px-0 pb-0 pt-0">
          {error && (
            <div role="alert" className="px-2 py-1 text-[11px] text-destructive">
              {error}
            </div>
          )}
          {groups.map((g) => (
            <PaletteGroupView key={g.group} group={g} />
          ))}
          <PaletteGroupView
            group={{
              group: "Оформление",
              items: [{ id: TEXT_PALETTE_ID, name: "Текст", preview: { w: 24, h: 24, ops: [] } }],
            }}
          />
        </CardContent>
      )}
    </Card>
  );
}
