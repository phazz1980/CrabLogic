import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { ExpanderItem, I2cTree } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { I2cDialog } from "@/components/I2cDialog";

/** Chips of the `set_expander` command: name, pins and the I²C addresses they answer on. */
export const EXPANDER_CHIPS = [
  { id: "pcf8574", name: "PCF8574", pins: 8, addresses: [0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27] },
  { id: "pcf8574a", name: "PCF8574A", pins: 8, addresses: [0x38, 0x39, 0x3a, 0x3b, 0x3c, 0x3d, 0x3e, 0x3f] },
  { id: "pcf8575", name: "PCF8575", pins: 16, addresses: [0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27] },
] as const;

export const hex = (address: number): string => `0x${address.toString(16).toUpperCase().padStart(2, "0")}`;

export interface ExpanderDialogProps {
  /** The expander being changed; null for a new one. */
  expander: ExpanderItem | null;
  /** The project's shared I²C bus; the expander is on it. */
  bus: I2cTree;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

/** Window of an I²C expander: name, chip, address, bus pins and the poll period. */
export function ExpanderDialog({ expander, bus, onClose, onSaved }: ExpanderDialogProps) {
  const [busOpen, setBusOpen] = useState(false);
  const [name, setName] = useState(expander?.id ?? "");
  const [chip, setChip] = useState(expander?.chip ?? "pcf8574");
  const chipInfo = EXPANDER_CHIPS.find((c) => c.id === chip) ?? EXPANDER_CHIPS[0];
  const [address, setAddress] = useState(expander?.address ?? chipInfo.addresses[0]);
  const [period, setPeriod] = useState(expander?.period ?? "20ms");
  const [error, setError] = useState<string | null>(null);

  const chooseChip = (id: string) => {
    setChip(id);
    const info = EXPANDER_CHIPS.find((c) => c.id === id);
    if (info && !(info.addresses as readonly number[]).includes(address)) setAddress(info.addresses[0]);
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const id = name.trim();
    if (!id) {
      setError("Укажите имя");
      return;
    }
    const args: Record<string, unknown> = {
      id: expander?.id ?? id,
      chip,
      address,
      // The pins come from the project's shared bus («Шина I²C» in the tree).
      sda: -1,
      scl: -1,
      period: period.trim() || "20ms",
    };
    if (expander && id !== expander.id) args.rename_to = id;
    try {
      await api.runCommand("set_expander", args);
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
      <Card role="dialog" aria-modal="true" aria-labelledby="expander-title" className="w-full max-w-sm">
        <CardHeader>
          <CardTitle id="expander-title" className="text-base">
            {expander ? `Расширитель «${expander.id}»` : "Новый расширитель"}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-3 text-sm">
            <label className="flex flex-col gap-1">
              Имя
              <input
                autoFocus
                className={field}
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="relays"
              />
            </label>
            <div className="grid grid-cols-2 gap-2">
              <label className="flex flex-col gap-1">
                Микросхема
                <select className={field} value={chip} onChange={(e) => chooseChip(e.target.value)}>
                  {EXPANDER_CHIPS.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.name} · {c.pins} выв.
                    </option>
                  ))}
                </select>
              </label>
              <label className="flex flex-col gap-1">
                Адрес I²C
                <select className={field} value={address} onChange={(e) => setAddress(Number(e.target.value))}>
                  {chipInfo.addresses.map((a) => (
                    <option key={a} value={a}>
                      {hex(a)}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <div className="flex items-center justify-between gap-2 rounded-md border border-border px-2 py-1.5">
              <span className="min-w-0 truncate text-xs">
                {bus.set
                  ? `Шина I²C: SDA GPIO${bus.sda} · SCL GPIO${bus.scl}`
                  : bus.sda >= 0
                    ? `Шина I²C платы по умолчанию: SDA GPIO${bus.sda} · SCL GPIO${bus.scl}`
                    : "Шина I²C не задана"}
              </span>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="size-6 shrink-0"
                onClick={() => setBusOpen(true)}
                title="Редактировать шину I²C"
                aria-label="Редактировать шину I²C"
              >
                <svg
                  className="size-4"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                >
                  <path d="M12.5 3H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h6.5" />
                  <path d="m15 5 4 4" />
                  <path d="m14 19 5-5 2 2-5 5-3 1z" />
                </svg>
              </Button>
            </div>
            <label className="flex flex-col gap-1">
              Период опроса входов
              <input className={field} value={period} onChange={(e) => setPeriod(e.target.value)} placeholder="20ms" />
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
                {expander ? "Сохранить" : "Добавить"}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
      {busOpen && <I2cDialog bus={bus} onClose={() => setBusOpen(false)} onSaved={onSaved} />}
    </div>
  );
}
