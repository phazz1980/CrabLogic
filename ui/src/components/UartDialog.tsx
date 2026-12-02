import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { UartConfig } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

/** Speeds offered for a UART; any other can be typed (as in egui). */
const SPEEDS = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800];
const FORMATS = ["8N1", "8E1", "8O1", "8N2", "8E2", "8O2", "7E1", "7O1"];

export interface UartDialogProps {
  config: UartConfig;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

/** Settings of one UART: speed, format, pins and the receive buffer. */
export function UartDialog({ config, onClose, onSaved }: UartDialogProps) {
  const [speed, setSpeed] = useState(String(config.speed));
  const [format, setFormat] = useState(config.format);
  const [rx, setRx] = useState(String(config.rx));
  const [tx, setTx] = useState(String(config.tx));
  const [de, setDe] = useState(String(config.de));
  const [buffer, setBuffer] = useState(String(config.rx_buffer));
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const int = (text: string, min: number, max: number, what: string) => {
      const n = Number(text);
      if (!Number.isInteger(n) || n < min || n > max) throw new Error(`${what}: целое число от ${min} до ${max}`);
      return n;
    };
    try {
      const next: UartConfig = {
        number: config.number,
        speed: int(speed, 300, 5_000_000, "Скорость"),
        format,
        rx: int(rx, -1, 48, "RX"),
        tx: int(tx, -1, 48, "TX"),
        de: int(de, -1, 48, "DE/RE"),
        rx_buffer: int(buffer, 64, 8192, "Буфер приёма"),
      };
      await api.busEdit({ action: "uart_set", config: next });
      await onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const field = "h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground";
  const pin = (label: string, value: string, set: (v: string) => void, hint: string) => (
    <label className="flex flex-col gap-1" title={hint}>
      {label}
      <input type="number" min={-1} max={48} className={field} value={value} onChange={(e) => set(e.target.value)} />
    </label>
  );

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
      <Card role="dialog" aria-modal="true" aria-labelledby="uart-title" className="w-full max-w-sm">
        <CardHeader>
          <CardTitle id="uart-title" className="text-base">
            UART{config.number}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-3 text-sm">
            <div className="grid grid-cols-2 gap-2">
              <label className="flex flex-col gap-1">
                Скорость, бод
                <input list="uart-speeds" className={field} value={speed} onChange={(e) => setSpeed(e.target.value)} />
                <datalist id="uart-speeds">
                  {SPEEDS.map((s) => (
                    <option key={s} value={s} />
                  ))}
                </datalist>
              </label>
              <label
                className="flex flex-col gap-1"
                title="биты данных, чётность (N — нет, E — чёт, O — нечет), стоп-биты"
              >
                Формат
                <select className={field} value={format} onChange={(e) => setFormat(e.target.value)}>
                  {FORMATS.map((f) => (
                    <option key={f} value={f}>
                      {f}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <div className="grid grid-cols-3 gap-2">
              {pin("RX", rx, setRx, "-1 — вывод чипа по умолчанию")}
              {pin("TX", tx, setTx, "-1 — вывод чипа по умолчанию")}
              {pin("DE/RE", de, setDe, "RS-485; -1 — без RS-485")}
            </div>
            <label className="flex flex-col gap-1">
              Буфер приёма, байт
              <input
                type="number"
                min={64}
                max={8192}
                className={field}
                value={buffer}
                onChange={(e) => setBuffer(e.target.value)}
              />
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
                Сохранить
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
