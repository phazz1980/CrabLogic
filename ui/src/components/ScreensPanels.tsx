import { useEffect, useState, useSyncExternalStore } from "react";
import * as api from "@crab/shared/api";
import type { BlockInfo } from "@crab/shared/api";
import type { I2cTree } from "@crab/shared/api";
import { I2cDialog } from "@/components/I2cDialog";
import { SubGroup } from "@/components/treeParts";
import {
  designerView,
  onDesignerView,
  sendToDesigner,
  startPanelDrag,
  widgetDragText,
} from "@crab/shared/components/designerLink";
import { ParamField } from "@/logic/PropertiesPanel";
import { WidgetName } from "@/components/WebWidgets";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";

const useView = () => useSyncExternalStore(onDesignerView, designerView);

/** Left panel of the screen constructor: the settings of the display it shows. */
export function DisplaySettings({
  revision,
  onEdited,
  onError,
}: {
  revision: number;
  onEdited: () => Promise<void>;
  onError: (e: unknown) => void;
}) {
  const { display } = useView();
  const [info, setInfo] = useState<BlockInfo | null>(null);
  const [bus, setBus] = useState<I2cTree | null>(null);
  const [busOpen, setBusOpen] = useState(false);

  useEffect(() => {
    if (!display) {
      setInfo(null);
      setBus(null);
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

  useEffect(() => {
    if (!display) return;
    let cancelled = false;
    api
      .projectTree()
      .then((tree) => !cancelled && setBus(tree.i2c))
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
  const commit = async (name: string, value: unknown) => {
    try {
      await api.runCommand("set_params", { id: info.id, params: { [name]: value } });
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };
  return (
    <SubGroup card title={`Дисплей ${info.id}`}>
      {bus && (
        <Card className="mb-1 shadow-none">
          <CardContent className="flex items-center justify-between gap-2 p-1.5 text-xs">
            <span className="min-w-0 truncate">
              {bus.set
                ? `Шина I²C: SDA GPIO${bus.sda} · SCL GPIO${bus.scl}`
                : bus.sda >= 0
                  ? `Шина I²C платы по умолчанию: SDA GPIO${bus.sda} · SCL GPIO${bus.scl}`
                  : "Шина I²C не задана"}
            </span>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-6 shrink-0"
              onClick={() => setBusOpen(true)}
              title="Редактировать шину I²C"
              aria-label="Редактировать шину I²C"
            >
              <svg
                className="size-4"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
              >
                <path d="M12.5 3H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h6.5" />
                <path d="m15 5 4 4" />
                <path d="m14 19 5-5 2 2-5 5-3 1z" />
              </svg>
            </Button>
          </CardContent>
        </Card>
      )}
      <div className="space-y-0.5">
        {info.params.filter((p) => p.name !== "sda" && p.name !== "scl").map((p) => (
          <ParamField
            key={`${p.name}:${revision}`}
            param={p}
            blockKind={info.kind}
            stacked
            onCommit={(v) => void commit(p.name, v)}
          />
        ))}
      </div>
      {busOpen && bus && <I2cDialog bus={bus} onClose={() => setBusOpen(false)} onSaved={onEdited} />}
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
