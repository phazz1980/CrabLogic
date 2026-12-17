import { createElement, useEffect, useState } from "react";
import { useFoldedGroup } from "@/components/collapseGroups";
import { ChevronDown, ChevronRight, Pencil, Plus, Trash2 } from "lucide-react";
import * as api from "@crab/shared/api";
import type { PaletteGroup, PaletteItem } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { PALETTE_DRAG_TYPE } from "@crab/shared/panel/geometry";
import { opToSvg } from "@crab/shared/panel/ops";
import { ElementEditorDialog } from "@/panel/ElementEditorDialog";
import type { ElementInfo } from "@/panel/elementForm";

export const TEXT_PALETTE_ID = "text/new";
const MODULE_PREFIX = "module/";

export interface PanelPaletteProps {
  revision?: number;
  onEdited?: () => void;
  onError?: (e: unknown) => void;
}

/** The drawing of an element, as a small paper tile. */
function Preview({ item }: { item: PaletteItem }) {
  const { w, h, ops } = item.preview;
  return (
    <svg
      viewBox={`0 0 ${w} ${h}`}
      width={34}
      height={34}
      className="shrink-0 rounded-sm"
      style={{ backgroundColor: "var(--panel-paper, #ffffff)" }}
      aria-hidden
    >
      {ops.map((op, i) => {
        const shape = opToSvg(op, true);
        return createElement(shape.tag, { key: i, ...shape.props }, shape.text);
      })}
    </svg>
  );
}

/** One row of the palette: dragged onto a sheet, it places the element there. */
function PaletteRow({
  item,
  onEdit,
  onDelete,
}: {
  item: PaletteItem;
  onEdit?: () => void;
  onDelete?: () => void;
}) {
  return (
    <div
      role="button"
      tabIndex={0}
      draggable
      title={`Перетащите «${item.name}» на лист`}
      onDoubleClick={onEdit}
      onDragStart={(e) => {
        e.dataTransfer.setData(PALETTE_DRAG_TYPE, item.id);
        e.dataTransfer.setData("text/plain", item.id);
        e.dataTransfer.effectAllowed = "copy";
      }}
      className="group flex cursor-grab items-center gap-1.5 rounded px-1.5 py-0.5 text-[11px] leading-tight hover:bg-accent/60 active:cursor-grabbing"
    >
      <span className="flex size-9 shrink-0 items-center justify-center">
        <Preview item={item} />
      </span>
      <span className="min-w-0 flex-1 truncate">{item.name}</span>
      {(onEdit || onDelete) && (
        <span className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100">
          {onEdit && (
            <button
              type="button"
              title={`Изменить «${item.name}»`}
              aria-label={`Изменить ${item.name}`}
              onClick={(e) => {
                e.stopPropagation();
                onEdit();
              }}
              className="rounded p-0.5 text-muted-foreground hover:bg-background hover:text-foreground"
            >
              <Pencil className="size-3" />
            </button>
          )}
          {onDelete && (
            <button
              type="button"
              title={`Удалить «${item.name}»`}
              aria-label={`Удалить ${item.name}`}
              onClick={(e) => {
                e.stopPropagation();
                onDelete();
              }}
              className="rounded p-0.5 text-muted-foreground hover:bg-background hover:text-destructive"
            >
              <Trash2 className="size-3" />
            </button>
          )}
        </span>
      )}
    </div>
  );
}

/** A palette group as its own card, folded at start as in egui. */
function PaletteGroupView({
  group,
  defaultOpen = false,
  onCreateElement,
  onEditElement,
  onDeleteElement,
}: {
  group: PaletteGroup;
  defaultOpen?: boolean;
  onCreateElement?: () => void;
  onEditElement?: (id: string) => void;
  onDeleteElement?: (id: string, name: string) => void;
}) {
  const { open, toggle } = useFoldedGroup(defaultOpen, "panel-palette:" + group.group);
  const isModules = group.group === "Модули";
  return (
    <Card className="shadow-none">
      <CardHeader className="p-0">
        <button
          type="button"
          aria-expanded={open}
          onClick={toggle}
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
        <CardContent className="space-y-0.5 px-1 pb-1 pt-0">
          {isModules && onCreateElement && (
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="mb-1 h-7 w-full justify-start px-2 text-[11px]"
              onClick={onCreateElement}
            >
              <Plus className="mr-1 size-3" />
              Новый элемент
            </Button>
          )}
          {group.items.map((item) => {
            const elementId = item.id.startsWith(MODULE_PREFIX)
              ? item.id.slice(MODULE_PREFIX.length)
              : null;
            return (
              <PaletteRow
                key={item.id}
                item={item}
                onEdit={elementId && onEditElement ? () => onEditElement(elementId) : undefined}
                onDelete={
                  elementId && onDeleteElement
                    ? () => onDeleteElement(elementId, item.name)
                    : undefined
                }
              />
            );
          })}
        </CardContent>
      )}
    </Card>
  );
}

/** The palette «Элементы» of the panel mode, folded at start with its groups. */
export function PanelPalette({ revision = 0, onEdited, onError }: PanelPaletteProps) {
  const [groups, setGroups] = useState<PaletteGroup[]>([]);
  const [error, setError] = useState<string | null>(null);
  const { open, toggle } = useFoldedGroup(false, "panel-palette");
  const [paletteRev, setPaletteRev] = useState(0);
  const [editorState, setEditorState] = useState<{ open: boolean; initial: ElementInfo | null }>({
    open: false,
    initial: null,
  });

  useEffect(() => {
    let cancelled = false;
    api.panelPalette().then(
      (next) => {
        if (!cancelled) {
          setGroups(next);
          setError(null);
        }
      },
      (e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [revision, paletteRev]);

  async function openEditElement(id: string) {
    try {
      const res = (await api.runCommand("list_panel_elements", {})) as {
        elements?: ElementInfo[];
      };
      const found = res?.elements?.find((e) => e.id === id) ?? null;
      if (!found) {
        throw new Error(`Элемент «${id}» не найден`);
      }
      setEditorState({ open: true, initial: found });
    } catch (e) {
      if (onError) onError(e);
      else setError(e instanceof Error ? e.message : String(e));
    }
  }

  async function deleteElement(id: string, name: string) {
    if (!window.confirm(`Удалить элемент «${name}»?`)) return;
    try {
      await api.runCommand("remove_panel_element", { id });
      setPaletteRev((r) => r + 1);
      onEdited?.();
    } catch (e) {
      if (onError) onError(e);
      else setError(e instanceof Error ? e.message : String(e));
    }
  }

  const count = groups.reduce((sum, g) => sum + g.items.length, 0);
  const hasModulesGroup = groups.some((g) => g.group === "Модули");
  const visibleGroups = hasModulesGroup
    ? groups
    : [...groups, { group: "Модули", items: [] }];

  return (
    <>
      <Card className="shadow-none">
        <CardHeader className="p-0">
          <button
            type="button"
            aria-expanded={open}
            onClick={toggle}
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
            {visibleGroups.map((g) => (
              <PaletteGroupView
                key={g.group}
                group={g}
                onCreateElement={() => setEditorState({ open: true, initial: null })}
                onEditElement={openEditElement}
                onDeleteElement={deleteElement}
              />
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

      {editorState.open && (
        <ElementEditorDialog
          initial={editorState.initial}
          onSaved={() => {
            setPaletteRev((r) => r + 1);
            onEdited?.();
          }}
          onClose={() => setEditorState({ open: false, initial: null })}
        />
      )}
    </>
  );
}
