import { useState, type FormEvent } from "react";
import { Plus, X } from "lucide-react";
import * as api from "@crab/shared/api";
import type { ElemType, StructField, StructVar } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ELEM_TYPES, parseScalar, scalarText } from "@crab/shared/logic/arrays";

export interface StructDialogProps {
  /** The structure being changed; null for a new one. */
  structure: StructVar | null;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

interface FieldRow {
  name: string;
  type: ElemType;
  /** Value after power-on as typed; empty — zero. */
  init: string;
}

/** Window of a structure: name, fields (name, type, value after power-on), description. */
export function StructDialog({ structure, onClose, onSaved }: StructDialogProps) {
  const [name, setName] = useState(structure?.name ?? "");
  const [rows, setRows] = useState<FieldRow[]>(
    (structure?.field ?? [{ name: "", type: "int" as ElemType }]).map((f) => ({
      name: f.name,
      type: f.type,
      init: scalarText(f.init),
    })),
  );
  const [description, setDescription] = useState(structure?.description ?? "");
  const [error, setError] = useState<string | null>(null);

  const change = (i: number, patch: Partial<FieldRow>) =>
    setRows((prev) => prev.map((r, j) => (j === i ? { ...r, ...patch } : r)));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const fields: StructField[] = [];
    for (const r of rows) {
      if (!r.name.trim()) continue;
      const field: StructField = { name: r.name.trim(), type: r.type };
      if (r.init.trim() !== "" || (r.type === "string" && r.init !== "")) {
        const v = parseScalar(r.type, r.init);
        if (v === undefined) {
          setError(`Значение поля «${field.name}» не подходит к типу ${r.type}`);
          return;
        }
        field.init = v;
      }
      fields.push(field);
    }
    if (fields.length === 0) {
      setError("Нужно хотя бы одно поле");
      return;
    }
    const next: StructVar = { name: name.trim(), field: fields };
    if (description.trim()) next.description = description.trim();
    try {
      await api.dataEdit({ action: "set_struct", old: structure?.name ?? null, structure: next });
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
      <Card role="dialog" aria-modal="true" aria-labelledby="struct-title" className="w-full max-w-md">
        <CardHeader>
          <CardTitle id="struct-title" className="text-base">
            {structure ? `Структура «${structure.name}»` : "Новая структура"}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-3 text-sm">
            <label className="flex flex-col gap-1">
              Имя
              <input autoFocus className={field} value={name} onChange={(e) => setName(e.target.value)} placeholder="recipe" />
            </label>
            <div className="flex flex-col gap-1">
              <div className="grid grid-cols-[1fr_6rem_6rem_2rem] gap-1 text-xs text-muted-foreground">
                <span>Поле</span>
                <span>Тип</span>
                <span>После включения</span>
              </div>
              {rows.map((r, i) => (
                <div key={i} className="grid grid-cols-[1fr_6rem_6rem_2rem] gap-1">
                  <input aria-label="Имя поля" className={field} value={r.name} onChange={(e) => change(i, { name: e.target.value })} />
                  <select
                    aria-label="Тип поля"
                    className={field}
                    value={r.type}
                    onChange={(e) => change(i, { type: e.target.value as ElemType })}
                  >
                    {ELEM_TYPES.map((t) => (
                      <option key={t} value={t}>
                        {t}
                      </option>
                    ))}
                  </select>
                  <input
                    aria-label="Значение после включения"
                    className={field}
                    value={r.init}
                    placeholder="0"
                    onChange={(e) => change(i, { init: e.target.value })}
                  />
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Убрать поле"
                    onClick={() => setRows((prev) => prev.filter((_, j) => j !== i))}
                  >
                    <X />
                  </Button>
                </div>
              ))}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="self-start"
                onClick={() => setRows((prev) => [...prev, { name: "", type: "int", init: "" }])}
              >
                <Plus /> Поле
              </Button>
            </div>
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
                {structure ? "Сохранить" : "Добавить"}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
