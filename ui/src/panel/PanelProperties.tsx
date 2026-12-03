import { useEffect, useState, type ReactNode } from "react";
import * as api from "@crab/shared/api";
import type { PanelSheets } from "@crab/shared/api";
import { Card, CardContent } from "@/components/ui/card";
import { designationLabel, feederOptions, feederValue, NOT_CONNECTED, reconnectFeederArgs } from "@/panel/panelFeeder";
import type { PanelSelection } from "@crab/shared/panel/selection";

export const LANGUAGE_NAMES: Record<string, string> = {
  ru: "Русский",
  en: "Английский",
};

export const KIND_LABELS: Record<string, string> = {
  feed: "Ввод питания",
  breaker: "Автомат",
  rcd: "УЗО",
  fuse: "Предохранитель",
  switch: "Выключатель",
  earth: "Заземление",
  psu: "Блок питания",
  contactor: "Контактор",
  relay: "Реле",
  aux: "Дополнительный контакт",
  motor: "Двигатель",
  load: "Нагрузка",
  terminal: "Клемма",
  sensor: "Датчик",
  button: "Кнопка",
  module: "Модуль",
  line: "Линия питания",
};

/** Devices whose poles are chosen: 1/2 at 230 V, 3/4 at 400 V (`has_poles` in the editor). */
const POLE_KINDS = ["breaker", "rcd", "fuse", "switch", "contactor", "relay"];
/** Devices marked «вводной»: the lines of the feed end on them. */
const MAIN_KINDS = ["breaker", "rcd", "fuse", "switch"];

/** A device of the panel, as `get_panel` lists it (the fields of `crab_core::Device`). */
export interface PanelDeviceFull {
  id: string;
  kind: string;
  rating: string;
  part: string;
  comment?: string;
  bind: string;
  load: string;
  poles: number | null;
  of: string;
  form: string;
  series: string;
  from: string;
  via?: string;
  no_pe?: boolean;
  main?: boolean;
  pins?: string;
  names?: string[];
  conductors?: string[];
  data?: Record<string, string>;
  element?: string;
  free?: boolean;
}

export interface PanelTextFull {
  text_id: number;
  sheet: string;
  x_mm: number;
  y_mm: number;
  text: string;
  size: number;
  bold: boolean;
}

/** An element of the project the module is made from, with the data fields it defines. */
export interface PanelElementFull {
  id: string;
  name: string;
  fields?: { name: string; caption: string }[];
  power_phases?: number | null;
}

export interface PanelFreeTag {
  name: string;
  direction: string;
  digital: boolean;
}

export interface PanelRead {
  supply?: string;
  devices?: PanelDeviceFull[];
  texts?: PanelTextFull[];
  elements?: PanelElementFull[];
  free_tags?: PanelFreeTag[];
}

const INPUT_CLASS =
  "h-8 w-full min-w-0 rounded-md border border-input bg-background px-2 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

export function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="flex flex-col gap-1 text-sm">
      <span className="text-muted-foreground">{label}</span>
      {children}
    </label>
  );
}

/** A text field that commits on blur or Enter, and only when the value changed. */
export function TextField({
  label,
  value,
  placeholder,
  onCommit,
}: {
  label: string;
  value: string;
  placeholder?: string;
  onCommit: (value: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <Field label={label}>
      <input
        className={INPUT_CLASS}
        value={draft}
        placeholder={placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (draft !== value) onCommit(draft.trim());
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
    </Field>
  );
}

/** A list with an empty choice: the caption of the empty value is the first entry. */
export function ChoiceField({
  label,
  value,
  emptyLabel,
  options,
  onCommit,
}: {
  label: string;
  value: string;
  emptyLabel: string;
  options: { value: string; label: string }[];
  onCommit: (value: string) => void;
}) {
  return (
    <Field label={label}>
      <select aria-label={label} className={INPUT_CLASS} value={value} onChange={(e) => onCommit(e.target.value)}>
        <option value="">{emptyLabel}</option>
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
        {/* A value that is not in the list (a deleted tag) stays visible. */}
        {value !== "" && !options.some((o) => o.value === value) && <option value={value}>{value}</option>}
      </select>
    </Field>
  );
}

export function Static({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-2 py-1 text-sm">
      <span className="text-muted-foreground">{label}</span>
      <span className="min-w-0 truncate text-right" title={value}>
        {value}
      </span>
    </div>
  );
}

export const FORM_OPTIONS: { value: string; label: string }[] = [
  { value: "no", label: "Замыкающий" },
  { value: "nc", label: "Размыкающий" },
  { value: "changeover", label: "Переключающий" },
];

/** The value of «Питается от» for a device that is connected to nothing yet. */
export { NOT_CONNECTED };

/** Poles a supply allows: 1 or 2 at 230 V, 1 to 4 at 400 V. */
export function poleRange(supply: string | undefined): { lo: number; hi: number } {
  return supply === "ac400" ? { lo: 1, hi: 4 } : { lo: 1, hi: 2 };
}

export interface PanelPropertiesProps {
  info: PanelSheets | null;
  /** The selected element of the panel, or null. */
  selection: PanelSelection;
  /** Bumped after every change of the project; the device or text is read again. */
  revision: number;
  /** After a save: the selection to show next (undefined keeps it). */
  onEdited: (next?: PanelSelection) => void;
  onError: (e: unknown) => void;
  /** Nothing is selected: the settings of the schema and the sheets only (the left panel). */
  schemaOnly?: boolean;
  /** The items of the sheet shown: the turn and size of a label are read from them. */
  sheetItems?: api.SheetItem[];
}

/**
 * Settings of the selected element, by the rules of the egui editor (`panelview::properties`):
 * the fields depend on the kind of the device, the feeders come from `reconnect_panel_device`, the
 * poles from the supply. Shown in the settings window (`PanelDialog`).
 */
export function PanelProperties({
  info,
  selection,
  revision,
  onEdited,
  onError,
  schemaOnly = false,
  sheetItems,
}: PanelPropertiesProps) {
  const [read, setRead] = useState<PanelRead | null>(null);
  const labelItem = (key: string) => sheetItems?.find((it) => it.kind === "label" && it.key === key);
  // Quarter turns go round: 0, 90, 180, 270 and back to 0.
  const saveLabel = (key: string, turn: number, size: number) =>
    api.panelLayoutEdit({ kind: "label_style", key, turn, size }).then(() => onEdited(), onError);
  // The schema settings need the supply too, so the document is read when nothing is selected.
  const wanted = schemaOnly || (selection !== null && selection.kind !== "wire" && selection.kind !== "label");

  useEffect(() => {
    if (!wanted) return;
    let cancelled = false;
    api.runCommand("get_panel", {}).then(
      (r) => {
        if (!cancelled) setRead((r as PanelRead | null) ?? {});
      },
      (e) => {
        if (!cancelled) onError(e);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [wanted, revision, selection, onError]);

  if (selection && selection.kind === "device" && !schemaOnly) {
    const device = read?.devices?.find((d) => d.id === selection.id);
    if (!device) {
      return <p className="text-sm text-muted-foreground">Нет данных об устройстве {selection.id}.</p>;
    }
    const devices = read?.devices ?? [];
    const supply = read?.supply;
    const save = (args: Record<string, unknown>, next?: PanelSelection) => {
      api.runCommand("set_panel_device", { id: device.id, ...args }).then(() => onEdited(next), onError);
    };
    /** A coil (or the device of an auxiliary contact) renames the device: select the new id. */
    const bindCoil = (of: string) => {
      api.runCommand("set_panel_device", { id: device.id, of }).then((res) => {
        const id = (res as { id?: string } | null)?.id;
        onEdited(id && id !== device.id ? { kind: "device", id } : undefined);
      }, onError);
    };
    /** A real link: the feeder (or a branch), checked by the panel. */
    const connect = (fedBy: string) => {
      api
        .runCommand("reconnect_panel_device", reconnectFeederArgs(device.id, fedBy))
        .then(() => onEdited(), onError);
    };

    const kind = device.kind;
    const isAux = kind === "aux";
    const moduleHasPower =
      kind === "module" && ((read?.elements?.find((e) => e.id === device.element)?.power_phases ?? 0) > 0);
    // A relay is a coil: it has no poles (its contacts are devices of their own). Only a relay of an
    // old project, which still carries poles, keeps the field.
    const hasPoles = POLE_KINDS.includes(kind) && !(kind === "relay" && device.poles == null);
    const { lo, hi } = poleRange(supply);
    const otherIds = (filter: (d: PanelDeviceFull) => boolean) =>
      devices.filter((d) => d.id !== device.id && filter(d));
    const currentFeeder = feederValue(devices, device);
    const options = (list: PanelDeviceFull[]) => list.map((d) => ({ value: d.id, label: designationLabel(d) }));

    return (
      <Card className="shadow-none">
        <CardContent className="space-y-2 pt-0">
          <p className="pb-1 text-sm font-medium">{KIND_LABELS[kind] ?? kind}</p>
          <TextField
            label="Обозначение"
            value={device.id}
            onCommit={(id) => {
              if (id !== "") save({ new_id: id }, { kind: "device", id });
            }}
          />
          <TextField
            label="Параметры"
            value={device.rating}
            placeholder="230 В, 9 А"
            onCommit={(v) => save({ rating: v })}
          />
          {hasPoles && (
            <Field label="Полюсов">
              <select
                aria-label="Полюсов"
                className={INPUT_CLASS}
                value={String(device.poles ?? hi)}
                onChange={(e) => {
                  const p = Number(e.target.value);
                  save({ poles: p === hi ? null : p });
                }}
              >
                {Array.from({ length: hi - lo + 1 }, (_, i) => lo + i).map((p) => (
                  <option key={p} value={p}>
                    {p}
                  </option>
                ))}
              </select>
            </Field>
          )}
          <TextField label="Артикул" value={device.part} onCommit={(v) => save({ part: v })} />
          <TextField label="Комментарий" value={device.comment ?? ""} onCommit={(v) => save({ comment: v })} />

          {kind === "module" && (
            <>
              <Static label="Элемент" value={device.element ?? "—"} />
              {(read?.elements?.find((e) => e.id === device.element)?.fields ?? []).map((f) => (
                <TextField
                  key={f.name}
                  label={f.caption || f.name}
                  value={device.data?.[f.name] ?? ""}
                  onCommit={(v) => save({ data: { [f.name]: v } })}
                />
              ))}
            </>
          )}

          {kind === "line" && (
            <TextField
              label="Имена линий"
              value={(device.names ?? []).join(" ")}
              onCommit={(v) => save({ names: v.split(/\s+/).filter(Boolean) })}
            />
          )}

          {kind === "sensor" && (
            <ChoiceField
              label="Через клеммник"
              value={device.via ?? ""}
              emptyLabel="напрямую"
              options={options(devices.filter((d) => d.kind === "terminal"))}
              onCommit={(v) => save({ via: v })}
            />
          )}

          {kind === "terminal" && (
            <>
              <ChoiceField
                label="Продолжает"
                value={device.of}
                emptyLabel="нет"
                options={options(devices.filter((d) => d.kind === "terminal"))}
                onCommit={(v) => save({ of: v })}
              />
              <label className="flex items-center justify-between gap-2 py-1 text-sm">
                <span className="text-muted-foreground">Клемма PE</span>
                <input
                  type="checkbox"
                  aria-label="Клемма PE"
                  checked={!device.no_pe}
                  onChange={(e) => save({ no_pe: !e.target.checked })}
                />
              </label>
            </>
          )}

          {MAIN_KINDS.includes(kind) && (
            <label className="flex items-center justify-between gap-2 py-1 text-sm">
              <span className="text-muted-foreground">Вводной</span>
              <input
                type="checkbox"
                aria-label="Вводной"
                checked={device.main === true}
                onChange={(e) => save({ main: e.target.checked })}
              />
            </label>
          )}

          {kind === "contactor" && (
            <ChoiceField
              label="Катушка"
              value={device.of}
              emptyLabel="своя"
              options={options(otherIds((d) => ["contactor", "relay"].includes(d.kind)))}
              onCommit={bindCoil}
            />
          )}

          {isAux && (
            <>
              <ChoiceField
                label="Аппарат"
                value={device.of}
                emptyLabel="нет"
                options={options(otherIds((d) => ["relay", "module", "breaker", "rcd"].includes(d.kind)))}
                onCommit={bindCoil}
              />
              <Field label="Тип контакта">
                <select
                  aria-label="Тип контакта"
                  className={INPUT_CLASS}
                  value={device.form || "no"}
                  onChange={(e) => save({ form: e.target.value })}
                >
                  {FORM_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </Field>
              <TextField
                label="Выводы"
                value={device.pins ?? ""}
                placeholder="21-22"
                onCommit={(v) => save({ pins: v })}
              />
              <ChoiceField
                label="Цепь контакта"
                value={device.series}
                emptyLabel="вход платы"
                options={options(otherIds((d) => isCoilKind(d.kind)))}
                onCommit={(v) => save({ series: v })}
              />
            </>
          )}

          {kind !== "line" && kind !== "earth" && (kind !== "module" || moduleHasPower) && !isAux && (
            <ChoiceField
              label="Питается от"
              value={currentFeeder}
              emptyLabel="напрямую от ввода"
              options={feederOptions(devices, device)}
              onCommit={connect}
            />
          )}

          <div className="flex flex-wrap gap-2 pt-2">
            <button
              type="button"
              className="rounded-md border border-input px-2 py-1 text-xs hover:bg-accent/60"
              onClick={() =>
                api
                  .runCommand("move_panel_symbol", { id: device.id, view: "power", reset: true })
                  .then(() => onEdited(), onError)
              }
            >
              Сбросить положение
            </button>
            <button
              type="button"
              className="rounded-md border border-destructive/50 px-2 py-1 text-xs text-destructive hover:bg-destructive/10"
              onClick={() => {
                if (!window.confirm(`Удалить «${device.id}» из проекта?`)) return;
                api.runCommand("remove_panel_device", { id: device.id }).then(() => onEdited(null), onError);
              }}
            >
              Удалить из проекта
            </button>
          </div>
        </CardContent>
      </Card>
    );
  }

  if (selection && selection.kind === "text") {
    const text = read?.texts?.find((t) => t.text_id === selection.id);
    if (!text) {
      return <p className="text-sm text-muted-foreground">Нет данных о надписи {selection.id}.</p>;
    }
    const save = (args: Record<string, unknown>) => {
      api.runCommand("set_panel_text", { text_id: text.text_id, ...args }).then(() => onEdited(), onError);
    };
    return (
      <Card className="shadow-none">
        <CardContent className="space-y-2 pt-0">
          <p className="pb-1 text-sm font-medium">Надпись</p>
          <TextArea text={text.text} onCommit={(v) => save({ text: v })} />
          <TextField
            label="Размер шрифта (6–60)"
            value={String(text.size)}
            onCommit={(v) => {
              const size = Number(v);
              if (Number.isFinite(size) && size >= 6 && size <= 60 && size !== text.size) save({ size });
            }}
          />
          <button
            type="button"
            className="rounded-md border px-2 py-1 text-xs hover:bg-accent/60"
            onClick={() => {
              const key = `text:${text.text_id}`;
              saveLabel(key, ((labelItem(key)?.turn ?? 0) + 1) % 4, labelItem(key)?.size ?? 0);
            }}
          >
            Повернуть на 90°
          </button>
          <label className="flex items-center justify-between gap-2 py-1 text-sm">
            <span className="text-muted-foreground">Жирный</span>
            <input
              type="checkbox"
              aria-label="Жирный"
              checked={text.bold}
              onChange={(e) => save({ bold: e.target.checked })}
            />
          </label>
          <button
            type="button"
            className="rounded-md border border-destructive/50 px-2 py-1 text-xs text-destructive hover:bg-destructive/10"
            onClick={() => {
              if (!window.confirm("Удалить надпись?")) return;
              api
                .runCommand("set_panel_text", { text_id: text.text_id, remove: true })
                .then(() => onEdited(null), onError);
            }}
          >
            Удалить
          </button>
        </CardContent>
      </Card>
    );
  }

  if (selection && selection.kind === "label") {
    const item = labelItem(selection.key);
    const turn = (item?.turn ?? 0) % 4;
    const size = item?.size ?? 0;
    const drawn = item?.drawn_size ?? 12;
    return (
      <Card className="shadow-none">
        <CardContent className="space-y-2 pt-0">
          <p className="pb-1 text-sm font-medium">Надпись</p>
          <Static label="Ключ" value={selection.key} />
          <button
            type="button"
            className="rounded-md border px-2 py-1 text-xs hover:bg-accent/60"
            onClick={() => saveLabel(selection.key, (turn + 1) % 4, size)}
          >
            Повернуть на 90°
          </button>
          <Static label="Поворот" value={`${turn * 90}°`} />
          <TextField
            label="Размер шрифта (4–80)"
            value={String(size || drawn)}
            onCommit={(v) => {
              const n = Number(v);
              // The size it is drawn at anyway is the same as no size.
              if (Number.isInteger(n) && n >= 4 && n <= 80) saveLabel(selection.key, turn, n === drawn ? 0 : n);
            }}
          />
          {(turn !== 0 || size !== 0) && (
            <button
              type="button"
              className="rounded-md border px-2 py-1 text-xs hover:bg-accent/60"
              onClick={() => saveLabel(selection.key, 0, 0)}
            >
              Вернуть вид
            </button>
          )}
        </CardContent>
      </Card>
    );
  }

  if (selection && selection.kind === "wire") {
    return (
      <Card className="shadow-none">
        <CardContent className="space-y-1 pt-0">
          <p className="pb-1 text-sm font-medium">Провод</p>
          <Static label="Ключ" value={selection.key} />
        </CardContent>
      </Card>
    );
  }

  const supply = read?.supply;

  return (
    <Card className="shadow-none">
      <CardContent className="space-y-1 pt-0">
        <p className="pb-1 text-sm font-medium">Свойства схемы</p>
        {info ? (
          <>
            <Field label="Питание щита">
              <select
                aria-label="Питание щита"
                className={INPUT_CLASS}
                value={supply ?? "ac230"}
                onChange={(e) =>
                  api.runCommand("set_panel_supply", { supply: e.target.value }).then(() => onEdited(), onError)
                }
              >
                <option value="dc24">24 В постоянного</option>
                <option value="ac230">230 В, одна фаза</option>
                <option value="ac400">400 В, три фазы</option>
              </select>
            </Field>
            <Field label="Формат листов">
              <select
                aria-label="Формат листов"
                className={INPUT_CLASS}
                value={info.format.toLowerCase()}
                onChange={(e) =>
                  api.runCommand("set_panel_format", { format: e.target.value }).then(() => onEdited(), onError)
                }
              >
                <option value="a3">A3 — 420 × 297 мм</option>
                <option value="a4">A4 — 297 × 210 мм</option>
              </select>
            </Field>
            <Static label="Язык" value={LANGUAGE_NAMES[info.lang] ?? info.lang} />
            <Static label="Ошибок" value={String(info.errors)} />
            <div className="flex flex-wrap gap-1.5 pt-1.5">
              <button
                type="button"
                className="rounded-md border border-input px-2 py-1 text-[11px] hover:bg-accent/60"
                onClick={() => api.runCommand("rename_panel_by_sheets", {}).then(() => onEdited(), onError)}
                title="Дать устройствам обозначения с номером листа: K17.1, Q2.1…"
              >
                Обозначения по листам
              </button>
              <button
                type="button"
                className="rounded-md border border-input px-2 py-1 text-[11px] hover:bg-accent/60"
                onClick={() => {
                  if (!window.confirm("Вернуть все символы и провода на автоматические места?")) return;
                  api.runCommand("reset_panel_layout", {}).then(() => onEdited(), onError);
                }}
                title="Вернуть все символы и провода на автоматические места"
              >
                Разложить заново
              </button>
            </div>
          </>
        ) : (
          <p className="text-sm text-muted-foreground">Нет данных о щите.</p>
        )}
      </CardContent>
    </Card>
  );
}

function isCoilKind(kind: string): boolean {
  return kind === "contactor" || kind === "relay";
}

/** Multi-line text of a free text; commits on blur when changed. */
function TextArea({ text, onCommit }: { text: string; onCommit: (value: string) => void }) {
  const [draft, setDraft] = useState(text);
  useEffect(() => setDraft(text), [text]);
  return (
    <Field label="Текст">
      <textarea
        className="min-h-20 w-full resize-y rounded-md border border-input bg-background px-2 py-1 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (draft !== text && draft.trim() !== "") onCommit(draft);
        }}
      />
    </Field>
  );
}
