import { useState } from "react";
import * as api from "@crab/shared/api";
import type { FoundBoard } from "@crab/shared/api";
import { FIND_EMPTY_HINT, foundKey, foundTitle } from "@crab/shared/netfind";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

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
  const [found, setFound] = useState<FoundBoard[] | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const find = async () => {
    setBusy(true);
    setNote(null);
    setFound(null);
    try {
      setFound(await api.findBoards(host.trim() ? [host.trim()] : []));
    } catch (e) {
      setNote(String(e));
    } finally {
      setBusy(false);
    }
  };

  const byUsb = async () => {
    if (!port) return;
    setBusy(true);
    setNote(null);
    setFound(null);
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
      <div className="flex gap-1.5">
        <Button type="button" variant="outline" className="h-7 px-2 text-xs" disabled={busy} onClick={() => void find()}>
          Найти плату
        </Button>
        {port && (
          <Button type="button" variant="outline" className="h-7 px-2 text-xs" disabled={busy} onClick={() => void byUsb()}>
            Адрес по USB
          </Button>
        )}
      </div>
      {busy && <span className="text-muted-foreground">Поиск… ~4 с</span>}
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
