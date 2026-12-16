import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { UartConfig } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Markdown } from "@/components/Markdown";
import uartHelp from "../../../library/uart_config/docs.md?raw";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

/** Speeds offered for a UART; any other can be typed (as in egui). */
const SPEEDS = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800];
const FORMATS = ["8N1", "8E1", "8O1", "8N2", "8E2", "8O2", "7E1", "7O1"];

export interface UartDialogProps {
  config: UartConfig;
  legacy?: boolean;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

/** Settings of one UART: speed, format, pins and the receive buffer. */
export function UartDialog({ config, legacy = false, onClose, onSaved }: UartDialogProps) {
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
      await api.busEdit({ action: legacy ? "uart_migrate" : "uart_set", config: next });
      await onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const field = "h-7 min-w-0 w-full rounded-[4px] border border-input bg-background px-2 text-xs text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";
  const row = "grid grid-cols-[minmax(6rem,2fr)_minmax(0,3fr)] items-center gap-3 text-xs font-medium";
  const pin = (label: string, value: string, set: (v: string) => void, hint: string) => (
    <label className={row} title={hint}>
      <span>{label}</span>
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
      <Card role="dialog" aria-modal="true" aria-labelledby="uart-title" className="flex max-h-full w-full max-w-5xl flex-col">
        <CardHeader className="px-4 pb-2 pt-3">
          <CardTitle id="uart-title" className="text-sm">
            Настройки UART{config.number}
          </CardTitle>
        </CardHeader>
        <CardContent className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-4 pb-2 pt-0 md:flex-row md:overflow-hidden">
          <form id="uart-form" onSubmit={(e) => void submit(e)} className="min-h-0 space-y-1.5 self-start rounded-[4px] border p-2.5 md:w-[24rem] md:shrink-0 md:overflow-y-auto">
            {legacy && <p className="text-xs text-muted-foreground">При сохранении параметры перейдут из старого блока в настройки порта.</p>}
            <label className={row}>
              <span>Скорость, бод</span>
              <input list="uart-speeds" className={field} value={speed} onChange={(e) => setSpeed(e.target.value)} />
              <datalist id="uart-speeds">
                {SPEEDS.map((s) => <option key={s} value={s} />)}
              </datalist>
            </label>
            <label className={row}>
              <span>Формат</span>
              <select className={field} value={format} onChange={(e) => setFormat(e.target.value)}>
                {(!FORMATS.includes(format) ? [format, ...FORMATS] : FORMATS).map((f) => (
                  <option key={f} value={f}>{f}</option>
                ))}
              </select>
            </label>
            {pin("RX", rx, setRx, "−1 — вывод чипа по умолчанию")}
            {pin("TX", tx, setTx, "−1 — вывод чипа по умолчанию")}
            {pin("DE/RE", de, setDe, "RS‑485; −1 — без RS‑485")}
            <label className={row}>
              <span>Буфер RX, байт</span>
              <input type="number" min={64} max={8192} className={field} value={buffer} onChange={(e) => setBuffer(e.target.value)} />
            </label>
            {error && <div role="alert" className="text-xs text-destructive">{error}</div>}
          </form>
          <section aria-label="Справка UART" className="min-h-0 min-w-0 flex-1 overflow-y-auto border-t pt-2 text-sm md:border-l md:border-t-0 md:pl-3 md:pt-0">
            <Markdown text={uartHelp} />
          </section>
        </CardContent>
        <div className="flex justify-end gap-2 px-4 pb-3">
          <Button type="button" size="sm" variant="outline" onClick={onClose}>Отмена</Button>
          <Button type="submit" size="sm" form="uart-form">Сохранить</Button>
        </div>
      </Card>
    </div>
  );
}
