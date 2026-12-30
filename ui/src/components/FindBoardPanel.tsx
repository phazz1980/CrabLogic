import { useState } from "react";
import * as api from "@crab/shared/api";
import type { FoundBoard, FoundMqttBoard } from "@crab/shared/api";
import { FIND_EMPTY_HINT, foundKey, foundTitle } from "@crab/shared/netfind";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

/** Only an enrolled, correctly named, capability-advertising board can be selected. */
export function mqttTarget(f: FoundMqttBoard): string | null {
  return f.verified && /^c6-[0-9a-f]{12}$/.test(f.board.id) && f.board.capabilities.split(",").includes("mqtt_ota1")
    ? `mqtt:${f.board.id}` : null;
}
interface Props {
  /** Current value of the address field: tried first. */
  host: string;
  /** Serial port of the project; enables «Адрес по USB». */
  port?: string | null;
  onPick: (host: string) => void;
}

/** Buttons «Найти плату» / «Адрес по USB» with the list of found boards under them. */
export function FindBoardPanel({ host, port, onPick }: Props) {
  const [busy, setBusy] = useState(false);
  const [mqtt, setMqtt] = useState<FoundMqttBoard[] | null>(null);
  const [mqttBusy, setMqttBusy] = useState(false);
  const [found, setFound] = useState<FoundBoard[] | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const find = async () => {
    setBusy(true);
    setNote(null);
    setFound(null);
    setMqtt(null);
    try {
      setFound(await api.findBoards(host.trim() && !host.trim().startsWith("mqtt:") ? [host.trim()] : []));
    } catch (e) {
      setNote(String(e));
    } finally {
      setBusy(false);
    }
  };

  const findMqtt = async () => {
    setMqttBusy(true);
    setNote(null);
    setFound(null);
    setMqtt(null);
    try {
      setMqtt(await api.findMqttBoards());
    } catch (e) {
      setNote(String(e));
    } finally {
      setMqttBusy(false);
    }
  };

  const byUsb = async () => {
    if (!port) return;
    setBusy(true);
    setNote(null);
    setFound(null);
    setMqtt(null);
    try {
      const ip = await api.boardIpUsb(port);
      if (ip) onPick(ip);
      else setNote("Плата не сообщила адрес: не подключена к сети.");
    } catch (e) {
      setNote(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-1 text-xs">
      <div className="flex flex-wrap gap-1.5">
        <Button type="button" variant="outline" className="h-7 px-2 text-xs" disabled={busy || mqttBusy} onClick={() => void find()}>
          Найти плату
        </Button>
        <Button type="button" variant="outline" className="h-7 px-2 text-xs" disabled={busy || mqttBusy} onClick={() => void findMqtt()}>
          Поиск MQTT
        </Button>
        {port && (
          <Button type="button" variant="outline" className="h-7 px-2 text-xs" disabled={busy || mqttBusy} onClick={() => void byUsb()}>
            Адрес по USB
          </Button>
        )}
      </div>
      {busy && <span className="text-muted-foreground">Поиск… ~4 с</span>}
      {mqttBusy && <span className="text-muted-foreground">Поиск через MQTT-брокер...</span>}
      {mqtt && mqtt.length === 0 && <span className="text-muted-foreground">Платы через MQTT не найдены.</span>}
      {mqtt && mqtt.length > 0 && (
        <div className="flex flex-col rounded-md border border-input">
          {mqtt.map((f) => (
            <button type="button" key={f.board.id}
              disabled={!mqttTarget(f)}
              title={f.verified && !mqttTarget(f) ? "Нет поддержки MQTT OTA" : undefined}
              onClick={() => { const target = mqttTarget(f); if (target) { onPick(target); setMqtt(null); } }}
              className="flex items-center justify-between gap-2 px-2 py-1 text-xs text-left enabled:hover:bg-accent/60 disabled:cursor-not-allowed">
              <span>{f.board.name || f.board.id} · {f.board.chip} · {f.board.version}</span>
              <span className={cn("text-[11px]", f.verified ? "text-muted-foreground" : "text-(--md-warning)")}>
                {f.verified ? "Проверена" : "Не подтверждена"}
              </span>
            </button>
          ))}
          <span className="px-2 py-1 text-muted-foreground">Выбор по подтверждённому ID платы с поддержкой MQTT OTA.</span>
        </div>
      )}
      {note && <span className="text-muted-foreground">{note}</span>}
      {found && found.length === 0 && <span className="text-muted-foreground">{FIND_EMPTY_HINT}</span>}
      {found && found.length > 0 && (
        <div className="flex flex-col rounded-md border border-input">
          {found.map((f) => (
            <button
              key={f.ip}
              type="button"
              onClick={() => {
                onPick(f.ip);
                setFound(null);
              }}
              className="flex items-center justify-between gap-2 px-2 py-0.5 text-left text-xs hover:bg-accent/60"
            >
              <span>{foundTitle(f)}</span>
              <span className={cn("text-[11px]", !f.only_port && !f.has_key ? "text-(--md-warning)" : "text-muted-foreground")}>
                {foundKey(f)}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
