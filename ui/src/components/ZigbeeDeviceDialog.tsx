import { useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface ZigbeeDeviceDialogProps {
  onClose: () => void;
  onSaved: () => Promise<void>;
}

const field = "h-8 w-full rounded-md border border-input bg-background px-2 text-sm text-foreground";

/** Modal window to create an independent virtual Zigbee device on ESP32-C6. */
export function ZigbeeDeviceDialog({ onClose, onSaved }: ZigbeeDeviceDialogProps) {
  const [kind, setKind] = useState<api.ZigbeeVirtualKind>("light");
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void (async () => {
      try {
        await api.busEdit({ action: "zigbee_device_add", kind, name: name.trim() });
        await onSaved();
        onClose();
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      }
    })();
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
      <Card role="dialog" aria-modal="true" aria-labelledby="zb-dev-title" className="w-full max-w-sm">
        <CardHeader>
          <CardTitle id="zb-dev-title" className="text-base">
            Новое виртуальное устройство Zigbee
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3 text-sm">
            <p className="text-xs text-muted-foreground">
              Устройство получит отдельный стек, IEEE-адрес и карточку своей категории в Алисе.
              Endpoint добавляются внутрь него кнопкой «+».
            </p>
            <label className="flex flex-col gap-1">
              Категория
              <select
                className={field}
                value={kind}
                onChange={(e) => setKind(e.target.value as api.ZigbeeVirtualKind)}
              >
                <option value="light">Лампочка (On/Off, диммер, RGB)</option>
                <option value="switch">Выключатель</option>
                <option value="relay">Реле</option>
                <option value="plug">Розетка (On/Off, энергомониторинг)</option>
                <option value="button">Кнопка</option>
                <option value="meter">Счётчик (Вт / Вт·ч)</option>
                <option value="temp">Климат (температура, влажность, давление)</option>
                <option value="thermostat">Термостат</option>
                <option value="motion">Датчик движения</option>
                <option value="contact">Датчик открытия двери/окна</option>
                <option value="illuminance">Датчик освещённости</option>
              </select>
            </label>
            <label className="flex flex-col gap-1">
              Имя
              <input
                className={field}
                placeholder="Например, Свет или Розетки"
                value={name}
                onChange={(e) => setName(e.target.value)}
                autoFocus
              />
            </label>
            {error && <p className="text-xs text-destructive">{error}</p>}
            <div className="flex justify-end gap-2 pt-1">
              <Button type="button" variant="outline" size="sm" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" size="sm">
                Создать
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
