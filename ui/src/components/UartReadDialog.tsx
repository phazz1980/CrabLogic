import { useId, useState } from "react";
import * as api from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export function UartReadDialog({ ports, onClose, onSaved }: {
  ports: number[];
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  const title = useId();
  const [choice, setChoice] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const port = ports.find((number) => String(number) === choice);
  const submit = async () => {
    if (busy || port === undefined) return;
    setError(null);
    setBusy(true);
    try {
      await api.busEdit({ action: "uart_read_add", port });
      await onSaved();
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => { if (e.target === e.currentTarget && !busy) onClose(); }}
      onKeyDown={(e) => { if (e.key === "Escape" && !busy) onClose(); }}
    >
      <Card className="w-full max-w-sm" role="dialog" aria-modal="true" aria-labelledby={title}>
        <CardHeader><CardTitle id={title} className="text-sm">Добавить чтение UART</CardTitle></CardHeader>
        <CardContent>
          <form className="space-y-3 text-sm" onSubmit={(e) => { e.preventDefault(); void submit(); }}>
            {ports.length === 0 ? (
              <p>Свободных портов для чтения нет.</p>
            ) : (
              <label className="flex flex-col gap-1">
                Порт
                <select className="h-8 rounded-[4px] border border-input bg-background px-2"
                  value={port === undefined ? "" : choice} disabled={busy} onChange={(e) => setChoice(e.target.value)}
                >
                  <option value="" disabled>Выбери свободный порт</option>
                  {ports.map((p) => <option key={p} value={p}>{p === -1 ? "USB" : "UART" + p}</option>)}
                </select>
              </label>
            )}
            {error && <p role="alert" className="text-destructive">{error}</p>}
            <div className="flex justify-end gap-2">
              <Button type="button" size="sm" variant="outline" disabled={busy} onClick={onClose}>Отмена</Button>
              <Button type="submit" size="sm" disabled={busy || port === undefined}>Сохранить</Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
