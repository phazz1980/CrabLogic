import { useEffect, useState, useSyncExternalStore } from "react";
import { ExternalLink, Monitor, Smartphone, Tablet, type LucideIcon } from "lucide-react";
import * as api from "@crab/shared/api";
import type { BlockInfo } from "@crab/shared/api";
import { Switch } from "@/components/Switch";
import { SubGroup } from "@/components/treeParts";
import { designerView, onDesignerView, setDesignerView, type Width } from "@crab/shared/components/designerLink";
import { ParamField } from "@/logic/PropertiesPanel";
import { cn } from "@/lib/utils";

const WIDTHS: { w: Width; label: string; icon: LucideIcon }[] = [
  { w: "", label: "Ширина окна компьютера", icon: Monitor },
  { w: "768", label: "Ширина планшета, 768 px", icon: Tablet },
  { w: "390", label: "Ширина телефона, 390 px", icon: Smartphone },
];

interface Schema {
  logic: { block?: { id: string; type: string }[] };
}

export interface WebPagePanelProps {
  /** Changes after every edit: the settings are read again. */
  revision: number;
  onEdited: () => Promise<void>;
  onError: (e: unknown) => void;
}

/**
 * Left panel of the web constructor: the view switches («Правка», width) and the settings of the
 * page (the `web_ui` block). The widgets are on the right, the page itself in the centre.
 */
export function WebPagePanel({ revision, onEdited, onError }: WebPagePanelProps) {
  const view = useSyncExternalStore(onDesignerView, designerView);
  const [host, setHost] = useState<BlockInfo | null | undefined>(undefined);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      const schema = (await api.runCommand("get_schema", {})) as Schema;
      const id = schema.logic.block?.find((b) => b.type === "web_ui")?.id;
      const info = id ? await api.blockInfo(id) : null;
      if (!cancelled) setHost(info);
    })().catch((e: unknown) => {
      if (!cancelled) onError(e);
    });
    return () => {
      cancelled = true;
    };
  }, [revision, onError]);

  const edit = async (run: () => Promise<unknown>) => {
    try {
      await run();
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };

  return (
    <div className="space-y-1.5">
      <div className="flex items-center gap-2 rounded-xl border border-border bg-card px-2.5 py-1">
        <label
          className="flex flex-1 cursor-pointer items-center gap-2 text-xs"
          title="Включено: щелчок выделяет виджет, мышью его двигают и тянут за угол. Выключено: кнопки и ползунки страницы работают, как на плате."
        >
          <Switch checked={view.edit} onChange={(on) => setDesignerView({ edit: on })} label="Правка" />
          Правка
        </label>
        {WIDTHS.map(({ w, label, icon: Icon }) => (
          <button
            key={w || "pc"}
            type="button"
            title={label}
            aria-label={label}
            aria-pressed={view.width === w}
            onClick={() => setDesignerView({ width: w })}
            className={cn(
              "inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/60",
              view.width === w && "bg-secondary text-secondary-foreground",
            )}
          >
            <Icon className="size-4" />
          </button>
        ))}
        <button
          type="button"
          title="Открыть страницу во внешнем браузере — только просмотр, без правки"
          aria-label="Открыть во внешнем браузере"
          onClick={() => void api.openWebPreview().catch(onError)}
          className="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/60"
        >
          <ExternalLink className="size-4" />
        </button>
      </div>

      <SubGroup card title="Веб-страница">
        {host === undefined ? (
          <div className="px-2 py-0.5 text-xs text-muted-foreground">Загрузка…</div>
        ) : host === null ? (
          <button
            type="button"
            className="px-2 py-0.5 text-xs text-primary hover:underline"
            onClick={() => void edit(() => api.runCommand("add_block", { type: "web_ui", id: "ui" }))}
          >
            Добавить веб-интерфейс
          </button>
        ) : (
          <div
            className="space-y-0.5"
            title="Двойной щелчок по виджету (или Enter) открывает его свойства: подпись, единицы, цвета, привязку к схеме и слой."
          >
            {host.params.map((p) => (
              <ParamField
                key={`${p.name}:${revision}`}
                param={p}
                stacked
                onCommit={(v) =>
                  void edit(() => api.runCommand("set_params", { id: host.id, params: { [p.name]: v } }))
                }
              />
            ))}
          </div>
        )}
      </SubGroup>
    </div>
  );
}
