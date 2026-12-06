import { useEffect, useState, useSyncExternalStore } from "react";
import * as api from "@crab/shared/api";
import type { BlockInfo } from "@crab/shared/api";
import { SettingsIcon } from "@/components/SettingsIcon";
import { Empty, SubGroup } from "@/components/treeParts";
import {
  designerView,
  onDesignerView,
  sendToDesigner,
  startPanelDrag,
  widgetDragText,
} from "@crab/shared/components/designerLink";
import { WidgetName } from "@/components/WebWidgets";

const useView = () => useSyncExternalStore(onDesignerView, designerView);

/** Left panel of the screen constructor: the display it shows; its settings are in the properties window. */
export function DisplaySettings({
  revision,
  onOpenProperties,
  onError,
}: {
  revision: number;
  onOpenProperties: (id: string) => void;
  onError: (e: unknown) => void;
}) {
  const { display } = useView();
  const [info, setInfo] = useState<BlockInfo | null>(null);

  useEffect(() => {
    if (!display) {
      setInfo(null);
      return;
    }
    let cancelled = false;
    // the browser mock throws instead of rejecting
    Promise.resolve()
      .then(() => api.blockInfo(display))
      .then((v) => !cancelled && setInfo(v))
      .catch((e: unknown) => !cancelled && onError(e));
    return () => {
      cancelled = true;
    };
  }, [display, revision, onError]);

  if (!display || !info) {
    return (
      <div className="px-2 py-0.5 text-xs text-muted-foreground">
        Добавьте дисплей кнопкой «+» в разделе «Дисплеи» выше.
      </div>
    );
  }
  return (
    <SubGroup
      card
      title={`Дисплей ${info.id}`}
      action={
        <button
          type="button"
          title="Настройки дисплея"
          aria-label="Настройки дисплея"
          onClick={() => onOpenProperties(info.id)}
          className="inline-flex size-5 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <SettingsIcon className="size-3.5" />
        </button>
      }
    >
      <Empty text="Виджеты — из палитры справа." />
    </SubGroup>
  );
}

/** Right panel of the screen constructor: its palette (screen widgets or menu items). */
export function ScreenPalette() {
  const { palette } = useView();
  if (!palette || palette.items.length === 0) {
    return <div className="px-2 py-0.5 text-xs text-muted-foreground">Пусто</div>;
  }
  return (
    <SubGroup card title={palette.title} count={palette.items.length}>
      {palette.items.map((it) => (
        <div
          key={it.key}
          draggable
          title="Перетащите на экран или дважды щёлкните — элемент добавится на текущий экран."
          onDragStart={(e) => {
            e.dataTransfer.setData("text/plain", widgetDragText(it.key));
            startPanelDrag(widgetDragText(it.key));
            e.dataTransfer.effectAllowed = "copy";
          }}
          onDoubleClick={() => sendToDesigner({ add: it.key })}
          className="flex cursor-grab items-center rounded-md px-2 py-0.5 text-xs hover:bg-accent/60"
        >
          <WidgetName type={it.key} name={it.name} />
        </div>
      ))}
    </SubGroup>
  );
}
