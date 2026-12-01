import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { ArrayVar, ElemType } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ELEM_TYPES, parseItems, scalarText } from "@crab/shared/logic/arrays";

export interface ArrayDialogProps {
  /** The array being changed; null for a new one. */
  array: ArrayVar | null;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

/** Window of an array: name, element type, length, initial values (one per line), description. */
export function ArrayDialog({ array, onClose, onSaved }: ArrayDialogProps) {
  const [name, setName] = useState(array?.name ?? "");
  const [type, setType] = useState<ElemType>(array?.type ?? "int");
  const [len, setLen] = useState(String(array?.len ?? 8));
  const [items, setItems] = useState((array?.items ?? []).map(scalarText).join("\n"));
  const [description, setDescription] = useState(array?.description ?? "");
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const length = Number(len);
    if (!Number.isInteger(length) || length < 1) {
      setError("Длина — целое число больше 0");
      return;
    }
    const values = parseItems(type, items);
    if ("badLine" in values) {
      setError(`Начальное значение в строке ${values.badLine} не подходит к типу ${type}`);
      return;
    }
    if (values.length > length) {
      setError(`Начальных значений ${values.length}, а длина ${length}`);
      return;
    }
    const next: ArrayVar = { name: name.trim(), type, len: length };
    if (values.length > 0) next.items = values;
    if (description.trim()) next.description = description.trim();
    try {
      await api.dataEdit({ action: "set_array", old: array?.name ?? null, array: next });
      await onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const field = "h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground";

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
      <Card role="dialog" aria-modal="true" aria-labelledby="array-title" className="w-full max-w-sm">
        <CardHeader>
          <CardTitle id="array-title" className="text-base">
            {array ? `Массив «${array.name}»` : "Новый массив"}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-3 text-sm">
            <label className="flex flex-col gap-1">
              Имя
              <input autoFocus className={field} value={name} onChange={(e) => setName(e.target.value)} placeholder="temps" />
            </label>
            <div className="grid grid-cols-2 gap-2">
              <label className="flex flex-col gap-1">
                Тип элемента
                <select className={field} value={type} onChange={(e) => setType(e.target.value as ElemType)}>
                  {ELEM_TYPES.map((t) => (
                    <option key={t} value={t}>
                      {t}
                    </option>
                  ))}
                </select>
              </label>
              <label className="flex flex-col gap-1">
                Длина
                <input type="number" min={1} className={field} value={len} onChange={(e) => setLen(e.target.value)} />
              </label>
            </div>
            <label className="flex flex-col gap-1">
              Начальные значения — по одному в строке (остальные — ноль)
              <textarea
                rows={4}
                className="rounded-md border border-input bg-background px-2 py-1 font-mono text-sm text-foreground"
                value={items}
                onChange={(e) => setItems(e.target.value)}
              />
            </label>
            <label className="flex flex-col gap-1">
              Описание
              <input className={field} value={description} onChange={(e) => setDescription(e.target.value)} />
            </label>
            {error && (
              <div role="alert" className="text-xs text-destructive">
                {error}
              </div>
            )}
            <div className="flex justify-end gap-2">
              <Button type="button" variant="ghost" size="sm" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" size="sm">
                {array ? "Сохранить" : "Добавить"}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
