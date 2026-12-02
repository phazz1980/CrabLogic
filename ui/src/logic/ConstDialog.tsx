import { useState, type FormEvent } from "react";
import type { ViewPort } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { parseConst } from "@crab/shared/logic/canvasMenu";

export interface ConstDialogProps {
  block: string;
  port: ViewPort;
  /** Sets the constant; the value is already checked against the input type. */
  onApply: (value: boolean | number | string) => void;
  onClose: () => void;
}

const HINT: Partial<Record<ViewPort["ty"], string>> = {
  bool: "0 или 1",
  int: "целое число",
  float: "число",
  number: "число",
  string: "текст",
};

/** Small window to type the constant of an input (right click on the input, «Задать константу…»). */
export function ConstDialog({ block, port, onApply, onClose }: ConstDialogProps) {
  const [text, setText] = useState(port.value ?? "");
  const value = parseConst(port.ty, text);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (value === undefined) return;
    onApply(value);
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
      <Card role="dialog" aria-modal="true" aria-labelledby="const-dialog-title" className="w-full max-w-xs">
        <CardHeader>
          <CardTitle id="const-dialog-title" className="text-base">
            Константа {block}.{port.label || port.name}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3">
            <input
              autoFocus
              onFocus={(e) => e.currentTarget.select()}
              aria-label="Значение"
              value={text}
              onChange={(e) => setText(e.target.value)}
              placeholder={HINT[port.ty] ?? "значение"}
              aria-invalid={text.trim() !== "" && value === undefined}
              className="h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring aria-[invalid=true]:border-destructive"
            />
            <div className="flex justify-end gap-2">
              <Button type="button" variant="outline" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" disabled={value === undefined}>
                Задать
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
