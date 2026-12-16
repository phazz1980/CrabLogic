import { useState } from "react";
import { Plug, RefreshCw, Wifi } from "lucide-react";
import type { PortInfo } from "@crab/shared/api";
import { FindBoardPanel } from "@/components/FindBoardPanel";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

const NET = "__net";
const TCP = "tcp:";

/** The link to use: null for the default, a COM port, or `tcp:host` for a board on the network. */
export const linkOf = (port: string): string | null => (port === "" || port === TCP ? null : port);

/**
 * Port select of the top bar. «По сети…» turns the refresh button into a button that opens the
 * address field with the search of boards; the chosen link is `tcp:host`.
 */
export function PortPicker({
  ports,
  port,
  scanning,
  onPortChange,
  onScan,
}: {
  ports: PortInfo[];
  port: string;
  scanning: boolean;
  onPortChange: (port: string) => void;
  onScan: () => void;
}) {
  const isNet = port.startsWith(TCP);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");

  const edit = () => {
    setDraft(isNet ? port.slice(TCP.length) : "");
    setOpen(true);
  };
  const apply = () => {
    const host = draft.trim();
    onPortChange(host ? TCP + host : "");
    setOpen(false);
  };

  return (
    <>
      <div className="flex items-center gap-1 rounded-[4px] border border-input bg-background/60 px-2">
        {isNet ? <Wifi className="size-3.5 shrink-0 text-muted-foreground" /> : <Plug className="size-3.5 shrink-0 text-muted-foreground" />}
        <select
          aria-label="Порт"
          value={isNet ? NET : port}
          onChange={(e) => {
            if (e.target.value === NET) {
              onPortChange(TCP);
              setDraft("");
              setOpen(true);
            } else {
              onPortChange(e.target.value);
              setOpen(false);
            }
          }}
          className="h-7 max-w-40 bg-transparent pr-1 text-xs text-foreground outline-none"
        >
          <option value="">авто</option>
          {ports.map((p) => (
            <option key={p.name} value={p.name}>
              {p.label}
            </option>
          ))}
          <option value={NET}>{isNet && port.length > TCP.length ? `По сети: ${port.slice(TCP.length)}` : "По сети…"}</option>
        </select>
      </div>
      <div className="relative">
        {isNet ? (
          <Tooltip content="Адрес платы и поиск в сети">
            <Button variant="ghost" size="icon" aria-label="Адрес платы и поиск в сети" onClick={() => (open ? setOpen(false) : edit())}>
              <Wifi />
            </Button>
          </Tooltip>
        ) : (
          <Tooltip content="Найти порты заново">
            <Button variant="ghost" size="icon" aria-label="Найти порты заново" disabled={scanning} onClick={onScan}>
              <RefreshCw className={cn(scanning && "animate-spin")} />
            </Button>
          </Tooltip>
        )}
        {isNet && open && (
          <div className="absolute left-0 top-full z-50 mt-1 flex w-72 flex-col gap-2 rounded-[4px] border border-border bg-card p-2 text-card-foreground shadow-lg">
            <div className="flex gap-1.5">
              <input
                autoFocus
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") apply();
                  if (e.key === "Escape") setOpen(false);
                }}
                placeholder="192.168.1.50"
                aria-label="Адрес платы"
                className="h-7 min-w-0 flex-1 rounded-[4px] border border-input bg-background px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring"
              />
              <Button type="button" className="h-7 px-2 text-xs" onClick={apply}>
                Применить
              </Button>
            </div>
            <FindBoardPanel host={draft} onPick={setDraft} />
          </div>
        )}
      </div>
    </>
  );
}
