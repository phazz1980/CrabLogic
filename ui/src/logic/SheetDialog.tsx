import { useState, type FormEvent } from "react";
import type { SheetInfo } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface SheetDialogValues {
  name: string;
  comment: string;
  background: boolean;
  disabled: boolean;
}

export interface SheetDialogProps {
  number: number;
  info?: SheetInfo;
  onApply: (values: SheetDialogValues) => void;
  onClose: () => void;
}

/** The window of a sheet (double click on its header): name, comment, background task, disabled. */
export function SheetDialog({ number, info, onApply, onClose }: SheetDialogProps) {
  const [name, setName] = useState(info?.name ?? "");
  const [comment, setComment] = useState(info?.comment ?? "");
  const [background, setBackground] = useState(info?.background ?? false);
  const [disabled, setDisabled] = useState(info?.disabled ?? false);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    onApply({ name: name.trim(), comment: comment.trim(), background, disabled });
    onClose();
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
      <Card role="dialog" aria-modal="true" aria-labelledby="sheet-dialog-title" className="w-full max-w-sm">
        <CardHeader>
          <CardTitle id="sheet-dialog-title" className="text-base">
            Плата {number}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3 text-sm">
            <label className="flex flex-col gap-1">
              Наименование
              <input autoFocus className={field} value={name} onChange={(e) => setName(e.target.value)} />
            </label>
            <label className="flex flex-col gap-1">
              Комментарии
              <textarea
                rows={3}
                className="rounded-md border border-input bg-background px-2 py-1 text-sm text-foreground"
                value={comment}
                onChange={(e) => setComment(e.target.value)}
              />
            </label>
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={background} onChange={(e) => setBackground(e.target.checked)} />
              Фоновая задача (ядро 0)
            </label>
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={disabled} onChange={(e) => setDisabled(e.target.checked)} />
              Плата отключена
            </label>
            <div className="flex justify-end gap-2">
              <Button type="button" variant="ghost" size="sm" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" size="sm">
                Применить
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
