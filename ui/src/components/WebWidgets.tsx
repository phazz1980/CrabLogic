import { useEffect, useState, useSyncExternalStore } from "react";
import * as api from "@crab/shared/api";
import { SubGroup } from "@/components/treeParts";
import { widgetIcon } from "@/components/widgetIcons";
import {
  designerView,
  onDesignerView,
  sendToDesigner,
  startPanelDrag,
  widgetDragText,
} from "@crab/shared/components/designerLink";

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
export function WidgetName({ type, name, iconSvg }: { type: string; name: string; iconSvg?: string }) {
  if (iconSvg && iconSvg.trim().startsWith("<svg")) {
    return (
      <span className="flex min-w-0 items-center gap-1.5">
        <span
          className="inline-flex size-3.5 shrink-0 items-center justify-center text-muted-foreground [&>svg]:size-3.5"
          dangerouslySetInnerHTML={{ __html: iconSvg }}
        />
        <span className="truncate">{name}</span>
      </span>
    );
  }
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
 * Right panel of the web view: dynamic widget types exported from `CrabDashbord` schema
 * (falling back to the local block library until ready), plus widgets not placed on a page yet.
 */
export function WebWidgets({ revision }: { revision: number }) {
  const view = useSyncExternalStore(onDesignerView, designerView);
  const [fallbackTypes, setFallbackTypes] = useState<api.LibraryItem[]>([]);
  const [unplaced, setUnplaced] = useState<Block[]>([]);

  useEffect(() => {
    api
      .listBlockTypes()
      .then((all) =>
        setFallbackTypes(
          all
            .filter((t) => t.group === GROUP && t.type.startsWith("web_") && t.type !== "web_ui")
            .map((t) => ({ ...t, name: shortName(t.name) }))
            .sort((a, b) => a.name.localeCompare(b.name, "ru")),
        ),
      )
      .catch(() => setFallbackTypes([]));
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

  const dynamicItems =
    view.schema?.widgets && view.schema.widgets.length > 0
      ? view.schema.widgets
          .slice()
          .sort((a, b) => a.title.localeCompare(b.title, "ru"))
          .map((m) => ({
            type: m.type,
            name: m.title,
            description: m.description,
            iconSvg: m.iconSvg,
            aliases: m.aliases ?? [],
          }))
      : null;

  const items =
    dynamicItems ??
    fallbackTypes.map((t) => ({
      type: t.type,
      name: t.name,
      description: t.description,
      iconSvg: undefined as string | undefined,
      aliases: [] as string[],
    }));

  const name = (type: string) => {
    const short = type.replace(/^web_/, "");
    return (
      items.find(
        (t) => t.type === type || t.type === short || t.aliases.includes(short) || t.aliases.includes(type),
      )?.name ??
      fallbackTypes.find((t) => t.type === type)?.name ??
      type
    );
  };

  return (
    <div className="space-y-1.5">
      <SubGroup card title="Виджеты" count={items.length}>
        {items.map((t) => (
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
            <WidgetName type={t.type} name={t.name} iconSvg={t.iconSvg} />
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
