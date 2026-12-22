import { useEffect, useId, useState, type MouseEvent, type ReactNode } from "react";
import { SettingsIcon } from "@/components/SettingsIcon";
import * as api from "@crab/shared/api";
import type { BlockInfo, I2cTree, ParamInfo, VariableInfo } from "@crab/shared/api";
import { VariableTypeSelect } from "@/components/VariableTypeSelect";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { I2cDialog } from "@/components/I2cDialog";
import { cn } from "@/lib/utils";
import { durationMs, durationParts, durationText, joinParts } from "@crab/shared/logic/duration";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

const INPUT_CLASS =
  "h-7 w-full rounded-md border border-input bg-background px-2 text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

function Hint({ children }: { children: ReactNode }) {
  return <div className="text-xs text-muted-foreground">{children}</div>;
}

/**
 * The description of a parameter, shown only while the mouse is over its row: a floating note
 * (fixed, so the scrolling column does not clip it) in a slightly larger font than the row.
 */
function useHoverNote(text: string) {
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const handlers = text
    ? {
        onMouseEnter: (e: MouseEvent<HTMLElement>) => {
          const r = e.currentTarget.getBoundingClientRect();
          setAt({ x: r.left, y: r.bottom + 4 });
        },
        onMouseLeave: () => setAt(null),
      }
    : {};
  const note =
    at && text ? (
      <div
        role="tooltip"
        style={{ left: at.x, top: at.y }}
        className="pointer-events-none fixed z-[60] max-w-sm rounded-md border border-border bg-popover px-2.5 py-1.5 text-[13px] leading-snug text-popover-foreground shadow-md"
      >
        {text}
      </div>
    ) : null;
  return { handlers, note };
}

/** Switch for a bool parameter: applies at once. */
function BoolField({ value, onCommit }: { value: boolean; onCommit: (v: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={value}
      onClick={() => onCommit(!value)}
      className={cn(
        "relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring",
        value ? "border-primary bg-primary" : "border-input bg-muted",
      )}
    >
      <span
        className={cn(
          "inline-block size-3.5 rounded-full transition-transform",
          value ? "translate-x-[18px] bg-primary-foreground" : "translate-x-0.5 bg-muted-foreground",
        )}
      />
    </button>
  );
}

/** Number (int, float or pin). Commits on blur or Enter; an invalid value is reverted. */
function NumberField({ param, onCommit }: { param: ParamInfo; onCommit: (v: number) => void }) {
  const current = String(param.value ?? "");
  const [draft, setDraft] = useState(current);
  useEffect(() => setDraft(current), [current]);

  const commit = () => {
    const n = Number(draft);
    const isInt = param.kind !== "float";
    const valid =
      draft.trim() !== "" &&
      Number.isFinite(n) &&
      (!isInt || Number.isInteger(n)) &&
      (param.min === null || n >= param.min) &&
      (param.max === null || n <= param.max);
    if (!valid) {
      setDraft(current);
      return;
    }
    if (n !== Number(param.value)) onCommit(n);
  };

  return (
    <input
      type="number"
      className={INPUT_CLASS}
      value={draft}
      min={param.min ?? undefined}
      max={param.max ?? undefined}
      step={param.kind === "float" ? "any" : 1}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
      }}
    />
  );
}

/**
 * A time as minutes : seconds : milliseconds. Commits when a field is left or on Enter; an empty
 * field is 0, more than 59 s or 999 ms carries over; an invalid value is reverted.
 */
function DurationField({ param, onCommit }: { param: ParamInfo; onCommit: (v: string) => void }) {
  const current = String(param.value ?? "");
  const total = durationMs(current) ?? 0;
  const shown = durationParts(total);
  const initial = [String(shown.min), String(shown.sec), String(shown.ms)];
  const [fields, setFields] = useState(initial);
  useEffect(
    () => setFields([String(shown.min), String(shown.sec), String(shown.ms)]),
    [shown.min, shown.sec, shown.ms],
  );

  const commit = () => {
    const ms = joinParts(fields[0], fields[1], fields[2]);
    if (ms === null) {
      setFields(initial);
      return;
    }
    if (ms !== total || durationMs(current) === null) onCommit(durationText(ms));
    else setFields(initial);
  };

  const part = (i: number, unit: string, width: string) => (
    <label className="flex min-w-0 items-center gap-0.5" title={unit}>
      <input
        type="text"
        inputMode="numeric"
        aria-label={`${param.label}, ${unit}`}
        className={cn(INPUT_CLASS, width, "px-1 text-right tabular-nums")}
        value={fields[i]}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => setFields((f) => f.map((v, j) => (j === i ? e.target.value : v)))}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
      <span className="shrink-0 text-[11px] text-muted-foreground">{unit}</span>
    </label>
  );

  return (
    <div className="flex w-full items-center gap-1">
      {part(0, "мин", "w-11")}
      {part(1, "сек", "w-9")}
      {part(2, "мс", "w-11")}
    </div>
  );
}

/** Text parameter. Commits on blur or Enter. `keys` are offered as choices (saved SSIDs). */
function TextField({ param, onCommit, keys = [] }: { param: ParamInfo; onCommit: (v: string) => void; keys?: string[] }) {
  const current = String(param.value ?? "");
  const [draft, setDraft] = useState(current);
  useEffect(() => setDraft(current), [current]);
  const listId = useId();

  const commit = () => {
    const text = draft.trim();
    if (text !== current) onCommit(text);
  };

  return (
    <>
      <input
        type="text"
        className={INPUT_CLASS}
        value={draft}
        list={keys.length > 0 ? listId : undefined}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
      {keys.length > 0 && (
        <datalist id={listId}>
          {keys.map((k) => (
            <option key={k} value={k} />
          ))}
        </datalist>
      )}
    </>
  );
}

/** Keys remembered on this computer for a key parameter (saved SSIDs); empty when none or unreadable. */
function useSavedKeys(kind: string | undefined, param: string | undefined): string[] {
  const [keys, setKeys] = useState<string[]>([]);
  useEffect(() => {
    if (!kind || !param) return;
    let cancelled = false;
    // The choices are a convenience: a failed read leaves the field as a plain text box.
    api
      .savedKeys(kind, param)
      .then((k) => {
        if (!cancelled) setKeys(k);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [kind, param]);
  return keys;
}

/**
 * One parameter of the block: a control by its kind, or a select when it has choices. `stacked`
 * puts the label above the control, for a narrow side panel.
 */
export function ParamField({
  param,
  blockKind,
  busPin,
  onCommit,
  onToggleInput,
  showInputCol = false,
  disabled = false,
  stacked = false,
}: {
  param: ParamInfo;
  blockKind?: string;
  /** The pin the shared I²C bus gives this parameter (SDA / SCL of a display); shown when the block holds none. */
  busPin?: number;
  onCommit: (v: unknown) => void;
  /** Called when the user toggles turning this parameter into a block input. */
  onToggleInput?: (on: boolean) => void;
  /** Reserves a narrow right column so the input toggles stay aligned across rows. */
  showInputCol?: boolean;
  /** Renders the row visibly but disables editing (e.g. `time_on` when `single_cycle` is enabled). */
  disabled?: boolean;
  stacked?: boolean;
}) {
  const savedKeys = useSavedKeys(param.saved_for ? blockKind : undefined, param.saved_for ?? undefined);
  let control: ReactNode;
  if (param.choices.length > 0) {
    const index = param.choices.findIndex((c) => c.value === param.value);
    control = (
      <select
        aria-label={param.label}
        className={INPUT_CLASS}
        value={index}
        onChange={(e) => onCommit(param.choices[Number(e.target.value)].value)}
      >
        {index < 0 && <option value={-1}>{String(param.value)}</option>}
        {param.choices.map((c, i) => (
          <option key={i} value={i}>
            {c.label}
          </option>
        ))}
      </select>
    );
  } else if (param.pins) {
    const chosen = param.pins.find((c) => c.gpio === param.value);
    const isDisplay = blockKind === "oled" || blockKind === "lcd";
    if (isDisplay) {
      control = (
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="text-xs text-foreground">
            {param.value === -1 || param.value === undefined
              ? busPin !== undefined && busPin >= 0
                ? `GPIO${busPin} (шина I²C)`
                : "не используется"
              : `GPIO${String(param.value)}`}
          </span>
        </div>
      );
    } else {
      // A taken pin can still be chosen (two blocks on purpose), but it is orange and warned about.
      control = (
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <select
            aria-label={param.label}
            className={cn(INPUT_CLASS, chosen && !chosen.free && "text-(--md-warning)")}
            value={String(param.value)}
            onChange={(e) => onCommit(Number(e.target.value))}
          >
            {!chosen && <option value={String(param.value)}>GPIO{String(param.value)} — нет на плате</option>}
            {param.pins.map((c) => (
              <option key={c.gpio} value={c.gpio} className={c.free ? "text-foreground" : "text-(--md-warning)"}>
                {c.text}
              </option>
            ))}
          </select>
          {chosen && !chosen.free && (
            <span className="text-[11px] text-(--md-warning)">⚠ Вывод уже занят другим блоком.</span>
          )}
        </div>
      );
    }
  } else if (param.kind === "bool") {
    control = <BoolField value={param.value === true} onCommit={onCommit} />;
  } else if (param.kind === "int" || param.kind === "float" || param.kind === "pin") {
    control = <NumberField param={param} onCommit={onCommit} />;
  } else if (param.kind === "duration") {
    control = <DurationField param={param} onCommit={onCommit} />;
  } else {
    control = <TextField param={param} onCommit={onCommit} keys={savedKeys} />;
  }

  const hint = [param.description, param.as_input ? "Можно подать со входа блока." : ""].filter(Boolean).join("\n");
  const { handlers, note } = useHoverNote(hint);
  const canToggle = Boolean(onToggleInput && (param.can_input || param.as_input));
  return (
    <div
      aria-disabled={disabled || undefined}
      className={cn(
        "rounded-md px-1 py-0.5",
        disabled ? "pointer-events-none opacity-50" : "hover:bg-accent/40",
        stacked
          ? "flex flex-col gap-0.5"
          : showInputCol
            ? "grid grid-cols-[minmax(0,1fr)_13rem_1.25rem] items-center gap-2"
            : "grid grid-cols-[minmax(0,1fr)_13rem] items-center gap-2",
      )}
      {...handlers}
    >
      <span className={cn("truncate text-xs", hint && "cursor-help")}>
        {param.label}
        {param.as_input && <span className="ml-1 text-[11px] text-muted-foreground">⇠</span>}
      </span>
      <div className="flex min-w-0 items-center">{control}</div>
      {!stacked && showInputCol && (
        <div className="flex items-center justify-center">
          {canToggle ? (
            <input
              type="checkbox"
              className="size-3.5 cursor-pointer accent-primary"
              checked={param.as_input}
              title={param.as_input ? "Убрать вход блока" : "Сделать входом блока"}
              aria-label={`Сделать «${param.label}» входом`}
              onChange={(e) => onToggleInput?.(e.target.checked)}
            />
          ) : (
            <span className="size-3.5" aria-hidden="true" />
          )}
        </div>
      )}
      {note}
    </div>
  );
}

export interface PropertiesPanelProps {
  /** The selected block, or null. */
  blockId: string | null;
  /** Changes after every edit: the properties are read again. */
  revision: number;
  /** Reloads the project after a parameter is changed. */
  onEdited: () => Promise<void>;
  onError: (e: unknown) => void;
}

/** The write enable of a variable block, shown as its own row (the block gets the En input). */
const WRITE_ENABLE = "write_enable";
function writeEnableParam(info: BlockInfo): ParamInfo {
  const on = info.params.find((p) => p.name === WRITE_ENABLE)?.value === true;
  return {
    name: WRITE_ENABLE,
    label: "Вход разрешения записи (En)",
    kind: "bool",
    value: on,
    default: false,
    min: null,
    max: null,
    choices: [],
    description:
      "Только для этого блока: у него появляется логический вход En; значение записывается в переменную, только пока En = true.",
    as_input: false,
  };
}
/** Blocks that stand on the project's shared I²C bus: their pins come from it, not from the block. */
/** Properties of the selected block: its name, description and parameters. */
const I2C_KINDS = ["lcd", "oled", "pcf8574_in", "pcf8574_out"];

export function PropertiesPanel({ blockId, revision, onEdited, onError }: PropertiesPanelProps) {
  const [info, setInfo] = useState<BlockInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [bus, setBus] = useState<I2cTree | null>(null);
  const [busOpen, setBusOpen] = useState(false);
  const onBus = info !== null && I2C_KINDS.includes(info.kind);
  const [variable, setVariable] = useState<VariableInfo | null>(null);
  const varBlock = info !== null && (info.kind === "var_get" || info.kind === "var_set");
  const varName = info && varBlock ? info.params.find((p) => p.name === "var")?.value : undefined;

  // The variable of a read or write block: its type is changed here, on the block.
  useEffect(() => {
    if (typeof varName !== "string") {
      setVariable(null);
      return;
    }
    let cancelled = false;
    api
      .projectTree()
      .then((t) => {
        if (!cancelled) setVariable(t.variables.find((v) => v.name === varName) ?? null);
      })
      .catch((e: unknown) => {
        if (!cancelled) onError(e);
      });
    return () => {
      cancelled = true;
    };
  }, [varName, revision, onError]);

  const setVarType = async (ty: string) => {
    if (!variable) return;
    const args = { name: variable.name, type: ty, description: variable.description, retain: variable.retain };
    try {
      // The initial value stays if the new type takes it; otherwise it is dropped.
      try {
        await api.runCommand("set_variable", { ...args, init: variable.init });
      } catch {
        await api.runCommand("set_variable", { ...args, init: null });
      }
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };

  useEffect(() => {
    if (!onBus) return;
    let cancelled = false;
    api
      .projectTree()
      .then((t) => {
        if (!cancelled) setBus(t.i2c);
      })
      .catch((e: unknown) => {
        if (!cancelled) onError(e);
      });
    return () => {
      cancelled = true;
    };
  }, [onBus, revision, onError]);

  useEffect(() => {
    if (!blockId) {
      setInfo(null);
      setError(null);
      return;
    }
    let cancelled = false;
    api
      .blockInfo(blockId)
      .then((v) => {
        if (cancelled) return;
        setInfo(v);
        setError(null);
      })
      .catch((e: unknown) => {
        if (cancelled) return;
        setInfo(null);
        setError(errorText(e));
      });
    return () => {
      cancelled = true;
    };
  }, [blockId, revision]);

  const setParam = async (name: string, value: unknown) => {
    if (!info) return;
    const pin = info.params.find((p) => p.name === name)?.pins?.find((c) => c.gpio === value);
    const holder = pin && !pin.free ? pin.holder : undefined;
    if (pin && !pin.free && !holder && !window.confirm(`${pin.text}.\nВсё равно выбрать этот вывод?`)) return;
    if (holder && !window.confirm(`${pin!.text}.\nОсвободить вывод у «${holder.block}» и отдать этому блоку?`)) {
      return;
    }
    try {
      const own = { name: "set_params", args: { id: info.id, params: { [name]: value } } };
      // A saved SSID brings its saved password (the `local` value of the block) along.
      const dependent = info.params.find((p) => p.name === name)?.saved_for;
      const saved = dependent && typeof value === "string" ? await api.savedValue(info.kind, dependent, value) : null;
      const cmds: { name: string; args: Record<string, unknown> }[] = [];
      // One edit, one undo step: the old holder loses the pin, this block takes it.
      if (holder) cmds.push({ name: "set_params", args: { id: holder.block, params: { [holder.param]: -1 } } });
      cmds.push(own);
      if (dependent && saved !== null) cmds.push({ name: "set_params", args: { id: info.id, params: { [dependent]: saved } } });
      if (cmds.length === 1) await api.runCommand(own.name, own.args);
      else await api.runCommand("batch", { commands: cmds });
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };

  /** The write enable En of a variable block: only this block gets the input. */
  const setParamInput = async (name: string, on: boolean) => {
    if (!info) return;
    try {
      await api.runCommand("set_param_input", { block: info.id, param: name, on });
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };

  const setWriteEnable = async (on: boolean) => {
    if (!info) return;
    try {
      await api.runCommand("set_var_write_enable", { block: info.id, on });
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };

  /** A widget card: shows another widget instead; links to ports it lacks go away. */
  const swapWidget = async (withId: string) => {
    if (!info) return;
    try {
      const r = (await api.runCommand("swap_widget", { id: info.id, with: withId })) as { removed_links?: number };
      if (r?.removed_links) onError(`Снято связей с портами, которых нет у выбранного виджета: ${r.removed_links}`);
    } catch (e) {
      onError(e);
    }
    await onEdited();
  };

  if (!blockId) {
    return <Hint>Выберите элемент на холсте, чтобы увидеть его свойства.</Hint>;
  }
  if (error) {
    return (
      <div role="alert" className="text-xs text-destructive">
        {error}
      </div>
    );
  }
  if (!info) return <Hint>Загрузка свойств…</Hint>;

  return (
    <div className="space-y-1.5">
      {onBus && bus && (
        <Card className="shadow-none">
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
              title="Настроить шину…"
            >
              <SettingsIcon className="size-4" />
            </Button>
          </CardContent>
        </Card>
      )}
      <Card className="shadow-none">
        <CardHeader className="flex-row items-baseline gap-2 space-y-0 px-2.5 py-1.5">
          <CardTitle className="truncate text-sm">{info.name}</CardTitle>
          <span className="font-mono text-[11px] text-muted-foreground">{info.id}</span>
        </CardHeader>
        {info.description && (
          <CardContent className="px-2.5 pb-1.5 pt-0 text-xs text-muted-foreground">{info.description}</CardContent>
        )}
      </Card>

      <Card className="shadow-none">
        <CardContent className="space-y-0.5 p-1.5">
          {info.widgets && info.widgets.length > 0 && (
            <label className="flex items-center justify-between gap-2 px-1 py-0.5 text-xs">
              <span>Виджет</span>
              <select
                aria-label="Виджет"
                className={INPUT_CLASS}
                value={info.shown ?? ""}
                onChange={(e) => void swapWidget(e.target.value)}
              >
                {[...new Set(info.widgets.map((w) => w.group))].map((group) => (
                  <optgroup key={group} label={group}>
                    {info.widgets!
                      .filter((w) => w.group === group)
                      .map((w) => (
                        <option key={w.id} value={w.id}>
                          {w.title}
                        </option>
                      ))}
                  </optgroup>
                ))}
              </select>
            </label>
          )}
          {variable && (
            <label className="flex items-center justify-between gap-2 px-1 py-0.5 text-xs">
              <span>Тип переменной</span>
              <VariableTypeSelect label="Тип переменной" value={variable.ty}
                onChange={v => void setVarType(v)} className={INPUT_CLASS} />
            </label>
          )}
          {varBlock && (
            <ParamField
              key={`write_enable:${revision}`}
              param={writeEnableParam(info)}
              onCommit={(v) => void setWriteEnable(v === true)}
            />
          )}
          {info.params.length === 0 && !info.widgets?.length && !varBlock ? (
            <div className="px-1 text-xs text-muted-foreground">У блока нет параметров.</div>
          ) : (() => {
            const visibleParams = info.params
              .filter((p) => !(varBlock && p.name === WRITE_ENABLE))
              .filter((p) => {
                if (info.kind !== "zigbee_on_off" && info.kind !== "zigbee_sensor_probe") return true;
                if (p.name === "device") return false;
                const assigned = !!info.params.find((param) => param.name === "device")?.value;
                if (!assigned) return p.name !== "endpoint";
                if (info.kind === "zigbee_on_off") return !["profile", "slot"].includes(p.name);
                return !["device_kind", "profile", "slot"].includes(p.name);
              });
            const hasInputCol = visibleParams.some((p) => p.can_input || p.as_input);
            const genSingleCycle =
              info.kind === "generator" &&
              info.params.find((param) => param.name === "single_cycle")?.value === true;
            // Keep the `single_cycle` toggle below `time_on` and `time_off`/`period` so switching
            // modes swaps only the second input row and never makes the toggle jump vertically.
            const orderedParams =
              info.kind === "generator"
                ? [
                    ...visibleParams.filter((p) => p.name !== "single_cycle"),
                    ...visibleParams.filter((p) => p.name === "single_cycle"),
                  ]
                : visibleParams;
            return (
              <>
                {hasInputCol && (
                  <div className="grid grid-cols-[minmax(0,1fr)_13rem_1.25rem] items-center gap-2 px-1 text-[10px] text-muted-foreground">
                    <span />
                    <span />
                    <span className="text-center" title="Сделать параметр входом блока">⇠</span>
                  </div>
                )}
                {orderedParams.map((p) => (
                  <ParamField
                    key={`${p.name}:${revision}`}
                    param={p}
                    blockKind={info.kind}
                    busPin={onBus && bus ? (p.name === "sda" ? bus.sda : p.name === "scl" ? bus.scl : undefined) : undefined}
                    onCommit={(v) => void setParam(p.name, v)}
                    showInputCol={hasInputCol}
                    disabled={genSingleCycle && p.name === "time_on"}
                    onToggleInput={(on) => void setParamInput(p.name, on)}
                  />
                ))}
              </>
            );
          })()}
        </CardContent>
      </Card>
      {busOpen && bus && <I2cDialog bus={bus} onClose={() => setBusOpen(false)} onSaved={onEdited} />}
    </div>
  );
}
