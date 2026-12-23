import { useEffect, useState, useSyncExternalStore } from "react";
import { ExternalLink, Monitor, Moon, Smartphone, Sun, Tablet, X, type LucideIcon } from "lucide-react";
import * as api from "@crab/shared/api";
import type { BlockInfo } from "@crab/shared/api";
import { Switch } from "@/components/Switch";
import { SubGroup } from "@/components/treeParts";
import {
  designerView,
  onDesignerView,
  sendClMessage,
  setDesignerView,
  type PagePropDef,
  type Width,
} from "@crab/shared/components/designerLink";
import { ParamField } from "@/logic/PropertiesPanel";
import { cn } from "@/lib/utils";

const FALLBACK_WIDTHS: { id: Width; label: string; icon: LucideIcon }[] = [
  { id: "", label: "Ширина окна компьютера", icon: Monitor },
  { id: "768", label: "Ширина планшета, 768 px", icon: Tablet },
  { id: "390", label: "Ширина телефона, 390 px", icon: Smartphone },
];

const INPUT_CLASS =
  "h-7 w-full rounded-md border border-input bg-background px-2 text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** Host params owned directly by CrabLogic's `web_ui` block rather than dashboard-only schema. */
const HOST_OWNED_PARAMS = new Set(["pages"]);
const MQTT_HOST_PARAMS = new Set(["mqtt_prefix", "mqtt_device_id"]);

interface Schema {
  logic: { block?: { id: string; type: string }[] };
}

function isModeActive(modeId: string, currentWidth: string): boolean {
  if (modeId === currentWidth) return true;
  if (modeId === "desktop" && currentWidth === "") return true;
  if (modeId === "tablet" && currentWidth === "768") return true;
  if (modeId === "phone" && currentWidth === "390") return true;
  return false;
}

function readPagePropValue(prop: PagePropDef, panel: Record<string, unknown> | null): unknown {
  if (!panel) return prop.default;
  if (prop.key === "rows") {
    const grid = panel.grid as { rows?: unknown } | undefined;
    return typeof grid?.rows === "number" ? grid.rows : prop.default ?? 30;
  }
  if (prop.key === "cardInherit") {
    return panel.cardBg === "inherit";
  }
  return prop.key in panel && panel[prop.key] !== undefined ? panel[prop.key] : prop.default;
}

function toHexColor(val: string, fallback: string): string {
  const s = val.trim();
  if (/^#[0-9a-fA-F]{6}$/.test(s)) return s;
  if (/^#[0-9a-fA-F]{3}$/.test(s)) {
    return `#${s[1]}${s[1]}${s[2]}${s[2]}${s[3]}${s[3]}`;
  }
  return fallback;
}

function DynamicPagePropField({
  prop,
  value,
  onCommit,
}: {
  prop: PagePropDef;
  value: unknown;
  onCommit: (v: unknown) => void;
}) {
  const strVal = typeof value === "string" ? value : value == null ? "" : String(value);
  const [draft, setDraft] = useState(strVal);
  useEffect(() => setDraft(strVal), [strVal]);

  if (prop.type === "bool") {
    const checked = Boolean(value);
    return (
      <label className="flex cursor-pointer items-center justify-between gap-2 px-1 py-0.5 text-xs" title={prop.hint}>
        <span className="truncate text-foreground">{prop.label}</span>
        <Switch checked={checked} onChange={(on) => onCommit(on)} label={prop.label} />
      </label>
    );
  }

  if (prop.type === "select") {
    const options = prop.options ?? [];
    return (
      <div className="space-y-0.5 px-1 py-0.5" title={prop.hint}>
        <div className="text-[11px] text-muted-foreground">{prop.label}</div>
        <select
          aria-label={prop.label}
          className={INPUT_CLASS}
          value={strVal}
          onChange={(e) => onCommit(e.target.value)}
        >
          {options.map((opt) => (
            <option key={opt.value} value={opt.value}>
              {opt.label}
            </option>
          ))}
        </select>
      </div>
    );
  }

  if (prop.type === "number") {
    const commitNumber = () => {
      const n = Number(draft);
      if (draft.trim() === "" || !Number.isFinite(n)) {
        setDraft(strVal);
        return;
      }
      const clamped =
        typeof prop.min === "number" && n < prop.min
          ? prop.min
          : typeof prop.max === "number" && n > prop.max
            ? prop.max
            : n;
      if (clamped !== Number(value)) onCommit(clamped);
      else setDraft(String(clamped));
    };
    return (
      <div className="space-y-0.5 px-1 py-0.5" title={prop.hint}>
        <div className="text-[11px] text-muted-foreground">{prop.label}</div>
        <input
          type="number"
          aria-label={prop.label}
          className={INPUT_CLASS}
          value={draft}
          min={prop.min}
          max={prop.max}
          step={prop.step ?? 1}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commitNumber}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
          }}
        />
      </div>
    );
  }

  if (prop.type === "color") {
    const displayVal = strVal === "inherit" ? "" : strVal;
    const hex = toHexColor(displayVal, prop.key === "cardBg" ? "#ffffff" : "#f3f4f5");
    const commitColor = () => {
      const next = draft.trim();
      if (next !== strVal) onCommit(next);
    };
    return (
      <div className="space-y-0.5 px-1 py-0.5" title={prop.hint}>
        <div className="text-[11px] text-muted-foreground">{prop.label}</div>
        <div className="flex items-center gap-1">
          <input
            type="color"
            aria-label={`${prop.label} — палитра`}
            value={hex}
            onChange={(e) => {
              setDraft(e.target.value);
              onCommit(e.target.value);
            }}
            className="h-7 w-7 shrink-0 cursor-pointer rounded border border-input bg-background p-0.5"
          />
          <input
            type="text"
            aria-label={prop.label}
            className={INPUT_CLASS}
            value={draft === "inherit" ? "" : draft}
            placeholder={prop.placeholder ?? "авто"}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commitColor}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
            }}
          />
          {strVal !== "" && (
            <button
              type="button"
              title="Сбросить цвет"
              aria-label={`Сбросить ${prop.label}`}
              onClick={() => {
                setDraft("");
                onCommit("");
              }}
              className="inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/60"
            >
              <X className="size-3.5" />
            </button>
          )}
        </div>
      </div>
    );
  }

  const commitText = () => {
    const next = prop.type === "password" ? draft : draft.trim();
    if (next !== strVal) onCommit(next);
  };
  return (
    <div className="space-y-0.5 px-1 py-0.5" title={prop.hint}>
      <div className="text-[11px] text-muted-foreground">{prop.label}</div>
      <input
        type={prop.type === "password" ? "password" : "text"}
        aria-label={prop.label}
        autoComplete="off"
        className={INPUT_CLASS}
        value={draft}
        placeholder={prop.placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commitText}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
    </div>
  );
}

export interface WebPagePanelProps {
  /** Changes after every edit: the settings are read again. */
  revision: number;
  onEdited: () => Promise<void>;
  onError: (e: unknown) => void;
}

/**
 * Left panel of the web constructor: the view switches («Правка», dynamic viewport presets,
 * theme) and the settings of the page (driven by `view.schema.pageProps` when available).
 */
export function WebPagePanel({ revision, onEdited, onError }: WebPagePanelProps) {
  const view = useSyncExternalStore(onDesignerView, designerView);
  const [host, setHost] = useState<BlockInfo | null | undefined>(undefined);
  const [hasMqtt, setHasMqtt] = useState(false);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      const schema = (await api.runCommand("get_schema", {})) as Schema;
      const mqtt = Boolean(schema.logic.block?.some((b) => b.type === "mqtt"));
      const id = schema.logic.block?.find((b) => b.type === "web_ui")?.id;
      const info = id ? await api.blockInfo(id) : null;
      if (!cancelled) {
        setHasMqtt(mqtt);
        setHost(info);
      }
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

  const viewModes = view.schema?.viewModes;
  const pageProps = view.schema?.pageProps;
  const hostCoreParams = host ? host.params.filter((p) => HOST_OWNED_PARAMS.has(p.name)) : [];
  const mqttParams = host ? host.params.filter((p) => MQTT_HOST_PARAMS.has(p.name)) : [];

  return (
    <div className="space-y-1.5">
      <div className="flex flex-wrap items-center gap-1 rounded-xl border border-border bg-card px-2.5 py-1">
        {viewModes && viewModes.length > 0
          ? viewModes.map((mode) => (
              <button
                key={mode.id}
                type="button"
                title={mode.label}
                aria-label={mode.label}
                aria-pressed={isModeActive(mode.id, view.width)}
                onClick={() => setDesignerView({ width: mode.id })}
                className={cn(
                  "inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/60",
                  isModeActive(mode.id, view.width) && "bg-secondary text-secondary-foreground",
                )}
              >
                {mode.iconSvg.trim().startsWith("<svg") ? (
                  <span
                    className="inline-flex size-4 items-center justify-center [&>svg]:size-4"
                    dangerouslySetInnerHTML={{ __html: mode.iconSvg }}
                  />
                ) : (
                  <Monitor className="size-4" />
                )}
              </button>
            ))
          : FALLBACK_WIDTHS.map(({ id, label, icon: Icon }) => (
              <button
                key={id || "pc"}
                type="button"
                title={label}
                aria-label={label}
                aria-pressed={isModeActive(id || "desktop", view.width)}
                onClick={() => setDesignerView({ width: id })}
                className={cn(
                  "inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/60",
                  isModeActive(id || "desktop", view.width) && "bg-secondary text-secondary-foreground",
                )}
              >
                <Icon className="size-4" />
              </button>
            ))}
        <button
          type="button"
          title={view.theme === "dark" ? "Переключить на светлую тему" : "Переключить на тёмную тему"}
          aria-label="Светлая или тёмная тема панели"
          aria-pressed={view.theme === "dark"}
          onClick={() => setDesignerView({ theme: view.theme === "dark" ? "light" : "dark" })}
          className={cn(
            "inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/60",
            view.theme === "dark" && "bg-secondary text-secondary-foreground",
          )}
        >
          {view.theme === "dark" ? <Moon className="size-4" /> : <Sun className="size-4" />}
        </button>
        <button
          type="button"
          title="Открыть страницу во внешнем браузере. При активной USB-отладке доступно управление виджетами через форсировку, без неё доступен предпросмотр"
          aria-label="Открыть во внешнем браузере"
          data-debug-panel-nav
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
        ) : pageProps && pageProps.length > 0 ? (
          <div
            className="space-y-0.5"
            title="Двойной щелчок по виджету (или Enter) открывает его свойства: подпись, единицы, цвета, привязку к схеме и слой."
          >
            {hostCoreParams.map((p) => (
              <ParamField
                key={`${p.name}:${revision}`}
                param={p}
                stacked
                onCommit={(v) =>
                  void edit(() => api.runCommand("set_params", { id: host.id, params: { [p.name]: v } }))
                }
              />
            ))}
            {pageProps.map((prop) => (
              <DynamicPagePropField
                key={prop.key}
                prop={prop}
                value={readPagePropValue(prop, view.panel)}
                onCommit={(v) => {
                  sendClMessage({ cl: "setPageProps", patch: { [prop.key]: v } });
                  if (prop.key === "theme" && (v === "light" || v === "dark")) {
                    setDesignerView({ theme: v });
                  }
                }}
              />
            ))}
          </div>
        ) : (
          <div
            className="space-y-0.5"
            title="Двойной щелчок по виджету (или Enter) открывает его свойства: подпись, единицы, цвета, привязку к схеме и слой."
          >
            {host.params
              .filter((p) => p.name !== "enabled" && !MQTT_HOST_PARAMS.has(p.name))
              .map((p) => (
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

      {mqttParams.length > 0 && (
        <SubGroup card title="MQTT WebUI">
          <fieldset
            disabled={!hasMqtt}
            title={hasMqtt ? undefined : "Включите MQTT в проекте, чтобы активировать"}
            className={cn("m-0 min-w-0 space-y-0.5 border-0 p-0", !hasMqtt && "pointer-events-none opacity-50")}
          >
            {!hasMqtt && (
              <div className="px-1 pb-0.5 text-[11px] text-muted-foreground">
                Неактивно: включите MQTT в проекте
              </div>
            )}
            {mqttParams.map((p) => (
              <ParamField
                key={`${p.name}:${revision}`}
                param={p}
                stacked
                onCommit={(v) =>
                  void edit(() => api.runCommand("set_params", { id: host!.id, params: { [p.name]: v } }))
                }
              />
            ))}
          </fieldset>
        </SubGroup>
      )}
    </div>
  );
}
