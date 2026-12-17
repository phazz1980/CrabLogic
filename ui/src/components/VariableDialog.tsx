import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { VariableInfo } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { DEFAULT_VARIABLE_TYPE, isSelectableVariableType, isVariableName, VARIABLE_TYPES, variableTypeChoices } from "@crab/shared/logic/tags";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

const FIELD_CLASS =
  "h-9 w-full border border-input bg-background px-3 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** Integer types of `set_variable`; the rest of the numeric types take any number. */
const INTEGER_TYPES = new Set(VARIABLE_TYPES.filter((t) => t !== "float" && t !== "double" && t !== "bool" && t !== "String"));

/**
 * Reads the initial value as the type takes it: empty is no value (null), a bool is true or
 * false, a String is the text as is, a number must fit the type.
 */
export function parseInit(ty: string, text: string): { value: unknown } | { error: string } {
  const t = text.trim();
  if (t === "") return { value: null };
  if (ty === "bool") {
    if (/^(true|1)$/i.test(t)) return { value: true };
    if (/^(false|0)$/i.test(t)) return { value: false };
    return { error: "Начальное значение: true или false" };
  }
  if (ty === "String") return { value: text };
  const n = Number(t);
  if (!Number.isFinite(n)) return { error: "Начальное значение: число" };
  if (INTEGER_TYPES.has(ty) && !Number.isInteger(n)) {
    return { error: "Начальное значение: целое число" };
  }
  return { value: n };
}

export interface VariableDialogProps {
  /** The variable to edit, or null to create a new one. */
  variable: VariableInfo | null;
  onClose: () => void;
  /** Called after a successful save; the project is read again. */
  onSaved: () => Promise<void>;
}

/** Dialog to create or edit a variable: name, type, initial value, description, retain. */
export function VariableDialog({ variable, onClose, onSaved }: VariableDialogProps) {
  const [name, setName] = useState(variable?.name ?? "");
  const [ty, setTy] = useState(variable?.ty ?? DEFAULT_VARIABLE_TYPE);
  const [init, setInit] = useState(
    variable?.init === null || variable?.init === undefined ? "" : String(variable.init),
  );
  const [description, setDescription] = useState(variable?.description ?? "");
  const [retain, setRetain] = useState(variable?.retain ?? false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const trimmed = name.trim();
  const nameOk = isVariableName(trimmed);
  const title = variable ? `Переменная «${variable.name}»` : "Новая переменная";

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!nameOk) return;
    const parsed = parseInit(ty, init);
    if ("error" in parsed) {
      setError(parsed.error);
      return;
    }
    const args: Record<string, unknown> = {
      name: variable ? variable.name : trimmed,
      type: ty,
      init: parsed.value,
      description: description.trim(),
      retain,
    };
    if (variable && trimmed !== variable.name) args.rename_to = trimmed;
    setBusy(true);
    setError(null);
    try {
      await api.runCommand("set_variable", args);
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
      return;
    }
    await onSaved();
    onClose();
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <Card role="dialog" aria-modal="true" aria-labelledby="variable-dialog-title" className="w-full max-w-md">
        <CardHeader>
          <CardTitle id="variable-dialog-title" className="text-base">
            {title}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3">
            <label className="flex flex-col gap-1 text-sm">
              <span className="text-muted-foreground">Имя</span>
              <input
                autoFocus
                value={name}
                onChange={(e) => setName(e.target.value)}
                className={FIELD_CLASS}
                aria-invalid={trimmed !== "" && !nameOk}
              />
              {trimmed !== "" && !nameOk && (
                <span className="text-xs text-destructive">Имя не должно содержать управляющие символы</span>
              )}
            </label>

            <label className="flex flex-col gap-1 text-sm">
              <span className="text-muted-foreground">Тип</span>
              <select
                aria-label="Тип"
                value={ty}
                onChange={(e) => setTy(e.target.value)}
                className={FIELD_CLASS}
              >
                {variableTypeChoices(variable?.ty).map((t) => (
                  <option key={t} value={t} disabled={!isSelectableVariableType(t)}>
                    {t}
                  </option>
                ))}
              </select>
            </label>

            <label className="flex flex-col gap-1 text-sm">
              <span className="text-muted-foreground">Начальное значение</span>
              <input
                value={init}
                onChange={(e) => setInit(e.target.value)}
                placeholder="пусто — без значения"
                className={FIELD_CLASS}
              />
            </label>

            <label className="flex flex-col gap-1 text-sm">
              <span className="text-muted-foreground">Описание</span>
              <input
                value={description}
                onChange={(e) => setDescription(e.target.value)}
                className={FIELD_CLASS}
              />
            </label>

            <div className="flex items-center justify-between gap-3 text-sm">
              <span>Сохранять во флеш</span>
              <button
                type="button"
                role="switch"
                aria-checked={retain}
                onClick={() => setRetain((v) => !v)}
                className={cn(
                  "relative inline-flex h-6 w-11 shrink-0 items-center rounded-full border transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  retain ? "border-primary bg-primary" : "border-input bg-muted",
                )}
              >
                <span
                  className={cn(
                    "inline-block size-4 rounded-full transition-transform",
                    retain ? "translate-x-6 bg-primary-foreground" : "translate-x-1 bg-muted-foreground",
                  )}
                />
              </button>
            </div>

            {error && (
              <div role="alert" className="text-sm text-destructive">
                {error}
              </div>
            )}

            <div className="flex justify-end gap-2">
              <Button type="button" variant="outline" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" disabled={!nameOk || busy}>
                Сохранить
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
