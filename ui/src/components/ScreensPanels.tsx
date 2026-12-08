import { useSyncExternalStore } from "react";
import { SubGroup } from "@/components/treeParts";
import {
  designerView,
  onDesignerView,
  sendToDesigner,
  startPanelDrag,
  widgetDragText,
} from "@crab/shared/components/designerLink";
import { WidgetName } from "@/components/WebWidgets";

const useView = () => useSyncExternalStore(onDesignerView, designerView);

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
