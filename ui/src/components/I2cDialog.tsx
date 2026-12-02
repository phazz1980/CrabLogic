import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { I2cTree } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface I2cDialogProps {
  bus: I2cTree;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

const field = "h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground";

/** The shared I2C bus of the project: its SDA and SCL pins. Reset gives the board's bus back. */
export function I2cDialog({ bus, onClose, onSaved }: I2cDialogProps) {
  const [sda, setSda] = useState(String(bus.sda));
  const [scl, setScl] = useState(String(bus.scl));
  const [error, setError] = useState<string | null>(null);

  const run = async (action: () => Promise<void>) => {
    try {
      await action();
      await onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const pinOf = (text: string, what: string) => {
    const n = Number(text);
    if (!Number.isInteger(n) || n < 0 || n > 48) throw new Error(`${what}: номер вывода от 0 до 48`);
    return n;
  };

  // A pin another block holds can be chosen, but only after a warning (as for any pin).
  const confirmTaken = (gpio: number, what: string) => {
    const taken = bus.pins.find((c) => c.gpio === gpio && !c.free);
    return !taken || window.confirm(`${what}: ${taken.text}.\nВсё равно выбрать этот вывод?`);
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      const sdaPin = pinOf(sda, "SDA");
      const sclPin = pinOf(scl, "SCL");
      if (!confirmTaken(sdaPin, "SDA") || !confirmTaken(sclPin, "SCL")) return;
      await api.busEdit({ action: "i2c_set", sda: sdaPin, scl: sclPin });
    });
  };

  const pinSelect = (label: string, value: string, set: (v: string) => void) => (
    <label className="flex flex-col gap-1">
      {label}
      <select className={field} value={value} onChange={(e) => set(e.target.value)}>
        {!bus.pins.some((c) => String(c.gpio) === value) && <option value={value}>GPIO{value}</option>}
        {bus.pins.map((c) => (
          <option key={c.gpio} value={c.gpio} className={c.free ? undefined : "text-(--md-warning)"}>
            {c.text}
          </option>
        ))}
      </select>
    </label>
  );

  const takenNotes = [sda, scl].flatMap((v) => {
    const taken = bus.pins.find((c) => String(c.gpio) === v && !c.free);
    return taken ? [`GPIO${v} уже занят другим блоком.`] : [];
  });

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
      <Card role="dialog" aria-modal="true" aria-labelledby="i2c-title" className="w-full max-w-sm">
        <CardHeader>
          <CardTitle id="i2c-title" className="text-base">
            Шина I²C
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3 text-sm">
            <p className="text-xs text-muted-foreground">
              Общая для всех дисплеев, датчиков и расширителей проекта. Пока её не задали, действует шина платы по
              умолчанию.
            </p>
            {bus.pins.length > 0 ? (
              <div className="flex flex-col gap-2">
                {pinSelect("SDA", sda, setSda)}
                {pinSelect("SCL", scl, setScl)}
                {takenNotes.map((note) => (
                  <div key={note} className="text-[11px] text-(--md-warning)">
                    ⚠ {note}
                  </div>
                ))}
              </div>
            ) : (
              <div className="grid grid-cols-2 gap-2">
                <label className="flex flex-col gap-1">
                  SDA, вывод
                  <input
                    type="number"
                    min={0}
                    max={48}
                    className={field}
                    value={sda}
                    onChange={(e) => setSda(e.target.value)}
                  />
                </label>
                <label className="flex flex-col gap-1">
                  SCL, вывод
                  <input
                    type="number"
                    min={0}
                    max={48}
                    className={field}
                    value={scl}
                    onChange={(e) => setScl(e.target.value)}
                  />
                </label>
              </div>
            )}
            {error && (
              <div role="alert" className="text-xs text-destructive">
                {error}
              </div>
            )}
            <div className="flex justify-between gap-2 pt-1">
              <Button
                type="button"
                variant="ghost"
                onClick={() => void run(() => api.busEdit({ action: "i2c_clear" }))}
                disabled={!bus.set}
              >
                Сбросить
              </Button>
              <div className="flex gap-2">
                <Button type="button" variant="outline" onClick={onClose}>
                  Отмена
                </Button>
                <Button type="submit">Сохранить</Button>
              </div>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
