import { useEffect, useState } from "react";
import * as api from "@crab/shared/api";
import { SubGroup } from "@/components/treeParts";
import { widgetIcon } from "@/components/widgetIcons";
import { sendToDesigner, startPanelDrag, widgetDragText } from "@crab/shared/components/designerLink";

const GROUP = "Веб-интерфейс";

interface Block {
  id: string;
  type: string;
  tag?: unknown;
  row?: number;
  caption?: string;
}

/** «Веб-кнопка» → «Кнопка»: in the web view every widget is a web widget. */
function shortName(name: string): string {
  const t = name.replace(/^Веб-\s*/, "");
  return t ? t.charAt(0).toUpperCase() + t.slice(1) : name;
}

/** Icon and name of a widget row. */
export function WidgetName({ type, name }: { type: string; name: string }) {
  const Icon = widgetIcon(type);
  return (
    <span className="flex min-w-0 items-center gap-1.5">
      <Icon className="size-3.5 shrink-0 text-muted-foreground" />
      <span className="truncate">{name}</span>
    </span>
  );
}

const rowClass =
  "flex cursor-grab items-center justify-between gap-2 rounded-md px-2 py-0.5 text-xs hover:bg-accent/60";

/**
 * Right panel of the web view: the widget types (drag onto the page, or double click — to the end
 * of the current page) and the widgets not placed on a page yet.
 */
export function WebWidgets({ revision }: { revision: number }) {
  const [types, setTypes] = useState<api.LibraryItem[]>([]);
  const [unplaced, setUnplaced] = useState<Block[]>([]);

  useEffect(() => {
    api
      .listBlockTypes()
      .then((all) =>
        setTypes(
          all
            .filter((t) => t.group === GROUP && t.type.startsWith("web_") && t.type !== "web_ui")
            .map((t) => ({ ...t, name: shortName(t.name) }))
            .sort((a, b) => a.name.localeCompare(b.name, "ru")),
        ),
      )
      .catch(() => setTypes([]));
  }, []);

  useEffect(() => {
    (api.runCommand("get_schema", {}) as Promise<{ logic: { block?: Block[] } }>)
      .then((s) =>
        setUnplaced(
          (s.logic.block ?? []).filter(
            (b) => b.type.startsWith("web_") && b.type !== "web_ui" && !b.tag && !((b.row ?? 0) >= 1),
          ),
        ),
      )
      .catch(() => setUnplaced([]));
  }, [revision]);

  const name = (type: string) => types.find((t) => t.type === type)?.name ?? type;

  return (
    <div className="space-y-1.5">
      <SubGroup card title="Виджеты" count={types.length}>
        {types.map((t) => (
          <div
            key={t.type}
            draggable
            title={`${t.description}\nПеретащите на страницу или дважды щёлкните — виджет встанет в конец текущей страницы.`}
            onDragStart={(e) => {
              e.dataTransfer.setData("text/plain", widgetDragText(t.type));
              startPanelDrag(widgetDragText(t.type));
              e.dataTransfer.effectAllowed = "copy";
            }}
            onDoubleClick={() => sendToDesigner({ add: t.type })}
            className={rowClass}
          >
            <WidgetName type={t.type} name={t.name} />
          </div>
        ))}
      </SubGroup>
      {unplaced.length > 0 && (
        <SubGroup card title="Не размещённые" count={unplaced.length}>
          {unplaced.map((b) => (
            <div
              key={b.id}
              draggable
              title="Перетащите на страницу или щёлкните — виджет встанет в конец текущей страницы."
              onDragStart={(e) => {
                e.dataTransfer.setData("text/plain", b.id);
                startPanelDrag(b.id);
                e.dataTransfer.effectAllowed = "move";
              }}
              onClick={() => sendToDesigner({ place: b.id })}
              className={rowClass}
            >
              <WidgetName type={b.type} name={b.caption ?? b.id} />
              <span className="shrink-0 text-[11px] text-muted-foreground">{name(b.type)}</span>
            </div>
          ))}
        </SubGroup>
      )}
    </div>
  );
}
