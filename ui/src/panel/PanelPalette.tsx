import { createElement, useEffect, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import * as api from "@/api";
import type { PaletteGroup, PaletteItem } from "@/api";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { PALETTE_DRAG_TYPE } from "@/panel/geometry";
import { opToSvg } from "@/panel/ops";

/** The drawing of an element, as a small paper tile. */
function Preview({ item }: { item: PaletteItem }) {
  const { w, h, ops } = item.preview;
  return (
    <svg
      viewBox={`0 0 ${w} ${h}`}
      width={28}
      height={28}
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
      className="flex cursor-grab items-center gap-2 rounded-md px-2 py-1.5 text-sm outline-none hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring"
    >
      <Preview item={item} />
      <span className="min-w-0 truncate">{item.name}</span>
    </div>
  );
}

/** A folding group of the palette, with its title and count. */
function PaletteGroupView({ group }: { group: PaletteGroup }) {
  const [open, setOpen] = useState(true);
  return (
    <div className="space-y-0.5">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
        className="flex w-full items-center gap-1 rounded-sm px-1 py-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        {open ? (
          <ChevronDown className="size-4 shrink-0 text-muted-foreground" />
        ) : (
          <ChevronRight className="size-4 shrink-0 text-muted-foreground" />
        )}
        <span className="min-w-0 flex-1 truncate text-xs font-medium text-muted-foreground">{group.group}</span>
        <span className="text-xs text-muted-foreground">{group.items.length}</span>
      </button>
      {open && group.items.map((item) => <PaletteRow key={item.id} item={item} />)}
    </div>
  );
}

/** The palette «Элементы» of the panel mode: a section card above the device tree. */
export function PanelPalette() {
  const [groups, setGroups] = useState<PaletteGroup[]>([]);
  const [error, setError] = useState<string | null>(null);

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
      <CardHeader className="flex-row items-center justify-between pb-1">
        <CardTitle className="text-muted-foreground">Элементы</CardTitle>
        <span className="text-xs text-muted-foreground">{count}</span>
      </CardHeader>
      <CardContent className="space-y-1 px-2 pb-2 pt-0">
        {error && (
          <div role="alert" className="px-2 py-1 text-xs text-destructive">
            {error}
          </div>
        )}
        {groups.map((g) => (
          <PaletteGroupView key={g.group} group={g} />
        ))}
      </CardContent>
    </Card>
  );
}
