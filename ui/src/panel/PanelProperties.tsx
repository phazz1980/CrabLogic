import { useEffect, useState, type ReactNode } from "react";
import * as api from "@/api";
import type { PanelSheets } from "@/api";
import { Card, CardContent } from "@/components/ui/card";
import type { PanelSelection } from "@/panel/selection";

const LANGUAGE_NAMES: Record<string, string> = {
  ru: "Русский",
  en: "Английский",
};

const KIND_LABELS: Record<string, string> = {
  feed: "Ввод питания",
  breaker: "Автомат",
  rcd: "УЗО",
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
};

/** A device of the panel as `get_panel` lists it. */
interface PanelDeviceFull {
  id: string;
  kind: string;
  rating: string;
  part: string;
  bind: string;
  load: string;
  poles: number | null;
  of: string;
  form: string;
  series: string;
  from: string;
}

/** A free text of a sheet as `get_panel` lists it. */
interface PanelTextFull {
  text_id: number;
  sheet: string;
  x_mm: number;
  y_mm: number;
  text: string;
  size: number;
  bold: boolean;
}

interface PanelRead {
  devices?: PanelDeviceFull[];
  texts?: PanelTextFull[];
}

const INPUT_CLASS =
  "h-8 w-full min-w-0 rounded-md border border-input bg-background px-2 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="flex flex-col gap-1 text-sm">
      <span className="text-muted-foreground">{label}</span>
      {children}
    </label>
  );
}

/** A text field that commits on blur or Enter, and only when the value changed. */
function TextField({
  label,
  value,
  onCommit,
}: {
  label: string;
  value: string;
  onCommit: (value: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <Field label={label}>
      <input
        className={INPUT_CLASS}
        value={draft}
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

function Static({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-2 py-1 text-sm">
      <span className="text-muted-foreground">{label}</span>
      <span className="min-w-0 truncate text-right" title={value}>
        {value}
      </span>
    </div>
  );
}

const FORM_OPTIONS: { value: string; label: string }[] = [
  { value: "no", label: "Замыкающий" },
  { value: "nc", label: "Размыкающий" },
  { value: "changeover", label: "Переключающий" },
];

export interface PanelPropertiesProps {
  info: PanelSheets | null;
  /** The selected element of the panel, or null. */
  selection: PanelSelection;
  /** Bumped after every change of the project; the device or text is read again. */
  revision: number;
  /** After a save: the selection to show next (undefined keeps it). */
  onEdited: (next?: PanelSelection) => void;
  onError: (e: unknown) => void;
}

/** Right panel in the panel mode: the selected device, text or wire, or the properties of the schema. */
export function PanelProperties({ info, selection, revision, onEdited, onError }: PanelPropertiesProps) {
  const [read, setRead] = useState<PanelRead | null>(null);
  const wanted = selection !== null && selection.kind !== "wire" && selection.kind !== "label";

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

  if (selection && selection.kind === "device") {
    const device = read?.devices?.find((d) => d.id === selection.id);
    if (!device) {
      return <p className="text-sm text-muted-foreground">Нет данных об устройстве {selection.id}.</p>;
    }
    const save = (args: Record<string, unknown>, next?: PanelSelection) => {
      api
        .runCommand("set_panel_device", { id: device.id, ...args })
        .then(() => onEdited(next), onError);
    };
    return (
      <Card className="shadow-none">
        <CardContent className="space-y-2 pt-6">
          <p className="pb-1 text-sm font-medium">{KIND_LABELS[device.kind] ?? device.kind}</p>
          <TextField
            label="Обозначение"
            value={device.id}
            onCommit={(id) => {
              if (id !== "") save({ new_id: id }, { kind: "device", id });
            }}
          />
          <Static label="Вид" value={KIND_LABELS[device.kind] ?? device.kind} />
          <TextField label="Номинал" value={device.rating} onCommit={(v) => save({ rating: v })} />
          <TextField label="Артикул" value={device.part} onCommit={(v) => save({ part: v })} />
          <TextField label="Вход или выход проекта" value={device.bind} onCommit={(v) => save({ bind: v })} />
          <TextField label="Коммутирует или питает" value={device.load} onCommit={(v) => save({ load: v })} />
          <TextField label="Аппарат или двигатель" value={device.of} onCommit={(v) => save({ of: v })} />
          <TextField label="Цепь катушки (контактор)" value={device.series} onCommit={(v) => save({ series: v })} />
          <TextField label="Питается от" value={device.from} onCommit={(v) => save({ from: v })} />
          <Field label="Полюсов (пусто — все проводники)">
            <input
              className={INPUT_CLASS}
              type="number"
              min={1}
              max={4}
              defaultValue={device.poles ?? ""}
              key={`poles-${device.id}-${device.poles ?? "all"}`}
              onBlur={(e) => {
                const raw = e.currentTarget.value.trim();
                const next = raw === "" ? null : Number(raw);
                if (next !== null && !(Number.isInteger(next) && next >= 1 && next <= 4)) return;
                if (next !== device.poles) save({ poles: next });
              }}
            />
          </Field>
          {device.kind === "aux" && (
            <Field label="Форма контакта">
              <select
                aria-label="Форма контакта"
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
          )}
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
      api
        .runCommand("set_panel_text", { text_id: text.text_id, ...args })
        .then(() => onEdited(), onError);
    };
    return (
      <Card className="shadow-none">
        <CardContent className="space-y-2 pt-6">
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
          <div className="flex items-center justify-between gap-2 py-1 text-sm">
            <span className="text-muted-foreground">Жирный</span>
            <button
              type="button"
              role="switch"
              aria-checked={text.bold}
              aria-label="Жирный"
              onClick={() => save({ bold: !text.bold })}
              className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors ${
                text.bold ? "bg-primary" : "bg-input"
              }`}
            >
              <span
                className={`inline-block size-4 rounded-full bg-background shadow transition-transform ${
                  text.bold ? "translate-x-4" : "translate-x-0.5"
                }`}
              />
            </button>
          </div>
        </CardContent>
      </Card>
    );
  }

  if (selection && (selection.kind === "wire" || selection.kind === "label")) {
    return (
      <Card className="shadow-none">
        <CardContent className="space-y-1 pt-6">
          <p className="pb-1 text-sm font-medium">{selection.kind === "wire" ? "Провод" : "Надпись"}</p>
          <Static label="Ключ" value={selection.key} />
        </CardContent>
      </Card>
    );
  }

  return (
    <Card className="shadow-none">
      <CardContent className="space-y-1 pt-6">
        <p className="pb-1 text-sm font-medium">Свойства схемы</p>
        {info ? (
          <>
            <Static label="Формат" value={info.format} />
            <Static label="Язык" value={LANGUAGE_NAMES[info.lang] ?? info.lang} />
            <Static label="Ошибок" value={String(info.errors)} />
          </>
        ) : (
          <p className="text-sm text-muted-foreground">Нет данных о щите.</p>
        )}
      </CardContent>
    </Card>
  );
}

/** Multi-line text of a free text; commits on blur when changed. Shift+Enter makes a new line. */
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
