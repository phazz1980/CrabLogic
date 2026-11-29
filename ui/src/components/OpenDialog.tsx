import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface OpenDialogProps {
  onClose: () => void;
  onOpen: (path: string) => void;
}

/** Modal dialog to open a project by typing its path: the browser build only; the app uses the system dialog. */
export function OpenDialog({ onClose, onOpen }: OpenDialogProps) {
  const [path, setPath] = useState("");

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = path.trim();
    if (trimmed) onOpen(trimmed);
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
      <Card role="dialog" aria-modal="true" aria-labelledby="open-dialog-title" className="w-full max-w-md">
        <CardHeader>
          <CardTitle id="open-dialog-title" className="text-base">
            Открыть проект
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3">
            <label className="flex flex-col gap-1 text-sm">
              <span className="text-muted-foreground">Путь к файлу проекта (.crab)</span>
              <input
                autoFocus
                value={path}
                onChange={(e) => setPath(e.target.value)}
                placeholder="D:\проекты\pump.crab"
                className="h-9 rounded-lg border border-input bg-background px-3 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
              />
            </label>
            <div className="flex justify-end gap-2">
              <Button type="button" variant="outline" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" disabled={!path.trim()}>
                Открыть
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
