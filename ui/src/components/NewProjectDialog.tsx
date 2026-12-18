import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { Cpu } from "lucide-react";
import * as api from "@crab/shared/api";
import type { NewProjectOptions, ProjectExists, Status } from "@crab/shared/api";
import { FindBoardPanel } from "@/components/FindBoardPanel";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { groupExamples } from "@crab/shared/newproject";
import {
  buildCreateArgs,
  effectiveName,
  initialForm,
  validateForm,
  type LinkMode,
  type NewProjectForm,
  type StartMode,
} from "@crab/shared/newproject";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

const FIELD_CLASS =
  "h-7 w-full rounded-md border border-input bg-background px-2 text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

const TEXTAREA_CLASS =
  "w-full rounded-md border border-input bg-background px-2 py-1 text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

export interface NewProjectDialogProps {
  onClose: () => void;
  /** The project was created or an existing one opened; its status is the result. */
  onCreated: (status: Status) => void;
  /** Example id to start from (the «Примеры» menu); the form opens on «Пример» with it chosen. */
  initialExample?: string;
}

/** A labelled field: the label above, the control below, optional note under it. */
function Field({ label, children, note }: { label: string; children: ReactNode; note?: ReactNode }) {
  return (
    <label className="flex flex-col gap-0.5 text-xs">
      <span className="text-muted-foreground">{label}</span>
      {children}
      {note}
    </label>
  );
}

/** Two-way switch of a short list: the chosen item is pressed. */
function Segmented<T extends string>({
  label,
  value,
  items,
  onChange,
}: {
  label: string;
  value: T;
  items: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div role="group" aria-label={label} className="flex rounded-md border border-input p-0.5">
      {items.map((item) => (
        <button
          key={item.value}
          type="button"
          aria-pressed={value === item.value}
          onClick={() => onChange(item.value)}
          className={cn(
            "h-6 flex-1 rounded text-xs transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring",
            value === item.value ? "bg-primary text-primary-foreground" : "text-foreground hover:bg-muted",
          )}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}

/** «Новый проект»: name, controller or board, start (empty or example), link and folder. */
export function NewProjectDialog({ onClose, onCreated, initialExample }: NewProjectDialogProps) {
  const [options, setOptions] = useState<NewProjectOptions | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [form, setForm] = useState<NewProjectForm | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** Second step: the file name is taken, so the user picks what to do. */
  const [taken, setTaken] = useState<ProjectExists | null>(null);

  useEffect(() => {
    let alive = true;
    api
      .newProjectOptions()
      .then((o) => {
        if (!alive) return;
        setOptions(o);
        const first = initialForm(o);
        setForm(initialExample ? { ...first, start: "example", example: initialExample } : first);
      })
      .catch((e: unknown) => {
        if (alive) setLoadError(errorText(e));
      });
    return () => {
      alive = false;
    };
  }, [initialExample]);

  const update = (patch: Partial<NewProjectForm>) => setForm((f) => (f ? { ...f, ...patch } : f));

  const hint = options && form ? validateForm(form) : null;
  const createOff = options == null || form == null || hint != null || busy;

  const create = async (onExists?: "open" | "suggested") => {
    if (!options || !form) return;
    setBusy(true);
    setError(null);
    try {
      const outcome = await api.createProject(buildCreateArgs(form, options, onExists));
      if (outcome.exists) {
        setTaken(outcome);
        setBusy(false);
        return;
      }
      onCreated(outcome);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!createOff) void create();
  };

  const shell = (children: ReactNode) => (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <Card
        role="dialog"
        aria-modal="true"
        aria-labelledby="new-project-title"
        className="max-h-[90vh] w-full max-w-[460px] overflow-y-auto"
      >
        {children}
      </Card>
    </div>
  );

  if (loadError) {
    return shell(
      <>
        <CardHeader className="px-4 py-2.5">
          <CardTitle id="new-project-title" className="text-sm">
            Новый проект
          </CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-3">
          <div role="alert" className="text-sm text-destructive">
            {loadError}
          </div>
          <div className="flex justify-end">
            <Button type="button" variant="outline" onClick={onClose}>
              Отмена
            </Button>
          </div>
        </CardContent>
      </>,
    );
  }

  if (!options || !form) {
    return shell(
      <>
        <CardHeader className="px-4 py-2.5">
          <CardTitle id="new-project-title" className="text-sm">
            Новый проект
          </CardTitle>
        </CardHeader>
        <CardContent className="text-sm text-muted-foreground">Загрузка…</CardContent>
      </>,
    );
  }

  if (taken) {
    const name = effectiveName(form, options);
    return shell(
      <>
        <CardHeader className="px-4 py-2.5">
          <CardTitle id="new-project-title" className="text-sm">
            Проект «{name}» уже есть в папке
          </CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-3">
          <div className="break-all text-sm text-muted-foreground">{taken.path}</div>
          {error && (
            <div role="alert" className="text-sm text-destructive">
              {error}
            </div>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <Button type="button" variant="outline" onClick={onClose}>
              Отмена
            </Button>
            <Button type="button" variant="outline" disabled={busy} onClick={() => void create("suggested")}>
              Создать «{taken.suggested}»
            </Button>
            <Button type="button" disabled={busy} onClick={() => void create("open")}>
              Открыть существующий
            </Button>
          </div>
        </CardContent>
      </>,
    );
  }

  const selectedBoard = options.boards.find((b) => b.id === form.board);
  const mainControllers = options.controllers.filter((c) => c.main);
  const otherControllers = options.controllers.filter((c) => !c.main);
  const selectedExample = options.examples.find((x) => x.id === form.example);
  const controllerLocked = selectedBoard != null;

  return shell(
    <>
      <CardHeader className="px-4 py-2.5">
        <CardTitle id="new-project-title" className="text-sm">
          Новый проект
        </CardTitle>
      </CardHeader>
      <CardContent className="px-4 pb-3 pt-0">
        <form onSubmit={submit} className="flex flex-col gap-2.5">
          <Field label="Название">
            <input
              autoFocus
              value={form.name}
              onChange={(e) => update({ name: e.target.value })}
              placeholder={options.default_name}
              className={FIELD_CLASS}
            />
          </Field>

          <div className="flex flex-col gap-1 text-xs">
            <span className="text-muted-foreground">Контроллер</span>
            <div className="grid grid-cols-3 gap-1.5">
              {mainControllers.map((c) => {
                const picked = !controllerLocked && form.controller === c.fqbn;
                return (
                  <button
                    key={c.fqbn}
                    type="button"
                    disabled={controllerLocked}
                    aria-pressed={picked}
                    onClick={() => update({ controller: c.fqbn })}
                    className={cn(
                      "flex flex-col items-start gap-0.5 rounded-md border px-2 py-1.5 text-left outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
                      picked ? "border-primary bg-primary/10" : "border-input hover:bg-muted",
                    )}
                  >
                    <Cpu className="size-4 text-primary" aria-hidden="true" />
                    <span className="text-xs font-medium">{c.name}</span>
                    <span className="text-[11px] leading-tight text-muted-foreground">{c.hint}</span>
                  </button>
                );
              })}
            </div>
            <Field label="Другие контроллеры">
              <select
                aria-label="Другие контроллеры"
                disabled={controllerLocked}
                value={otherControllers.some((c) => c.fqbn === form.controller) ? form.controller : ""}
                onChange={(e) => {
                  if (e.target.value !== "") update({ controller: e.target.value });
                }}
                className={FIELD_CLASS}
              >
                <option value="">—</option>
                {otherControllers.map((c) => (
                  <option key={c.fqbn} value={c.fqbn}>
                    {c.name}
                  </option>
                ))}
              </select>
            </Field>
            {controllerLocked && (
              <span className="text-xs text-muted-foreground">Контроллер задаёт плата</span>
            )}
          </div>

          <Field label="Готовая плата">
            <select
              aria-label="Готовая плата"
              value={form.board}
              onChange={(e) => update({ board: e.target.value })}
              className={FIELD_CLASS}
            >
              <option value="">Нет</option>
              {options.boards.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.user ? `${b.name} (моя)` : b.name}
                </option>
              ))}
            </select>
          </Field>

          <div className="flex flex-col gap-1 text-xs">
            <span className="text-muted-foreground">Начать с</span>
            <Segmented<StartMode>
              label="Начать с"
              value={form.start}
              items={[
                { value: "empty", label: "Пустой проект" },
                { value: "example", label: "Пример" },
              ]}
              onChange={(start) => update({ start })}
            />
            {form.start === "example" && (
              <Field
                label="Пример"
                note={
                  selectedExample ? (
                    <span className="text-xs text-muted-foreground">{selectedExample.description}</span>
                  ) : null
                }
              >
                <select
                  aria-label="Пример"
                  value={form.example}
                  onChange={(e) => update({ example: e.target.value })}
                  className={FIELD_CLASS}
                >
                  {groupExamples(options.examples).map(({ title, items }) => (
                    <optgroup key={title} label={title}>
                      {items.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
                    </optgroup>
                  ))}
                </select>
              </Field>
            )}
          </div>

          <Field label="Описание">
            <textarea
              rows={1}
              value={form.description}
              onChange={(e) => update({ description: e.target.value })}
              className={TEXTAREA_CLASS}
            />
          </Field>

          <div className="flex flex-col gap-1 text-xs">
            <span className="text-muted-foreground">Связь с платой</span>
            <Segmented<LinkMode>
              label="Связь с платой"
              value={form.link}
              items={[
                { value: "usb", label: "USB" },
                { value: "network", label: "По сети" },
              ]}
              onChange={(link) => update({ link })}
            />
            {form.link === "network" && (
              <div className="grid grid-cols-2 gap-1.5">
                <Field label="Адрес платы">
                  <input
                    value={form.host}
                    onChange={(e) => update({ host: e.target.value })}
                    placeholder="192.168.1.50 или имя"
                    className={FIELD_CLASS}
                  />
                </Field>
                <Field label="Пароль">
                  <input
                    type="password"
                    value={form.password}
                    onChange={(e) => update({ password: e.target.value })}
                    className={FIELD_CLASS}
                  />
                </Field>
                <div className="col-span-2">
                  <FindBoardPanel host={form.host} onPick={(host) => update({ host })} />
                </div>
              </div>
            )}
          </div>

          {!api.isServer() && (
            <Field label="Папка">
              <input
                value={form.folder}
                onChange={(e) => update({ folder: e.target.value })}
                className={FIELD_CLASS}
              />
            </Field>
          )}

          {error && (
            <div role="alert" className="text-sm text-destructive">
              {error}
            </div>
          )}

          <div className="flex items-center justify-end gap-2">
            {hint && <span className="mr-auto text-xs text-muted-foreground">{hint}</span>}
            <Button type="button" variant="outline" onClick={onClose}>
              Отмена
            </Button>
            <Button type="submit" disabled={createOff}>
              Создать
            </Button>
          </div>
        </form>
      </CardContent>
    </>,
  );
}
