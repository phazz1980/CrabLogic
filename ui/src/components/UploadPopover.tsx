import { useEffect, useRef, useState } from "react";
import { Cpu, Upload } from "lucide-react";
import * as api from "@crab/shared/api";
import type { PortInfo } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

export interface UploadPopoverProps {
  disabled: boolean;
  onUpload: (port: string | null, debug: boolean) => void;
  onFlash: (port: string | null) => void;
}

/** «Залить на плату»: a popover with the port, the debug switch and the two upload actions. */
export function UploadPopover({ disabled, onUpload, onFlash }: UploadPopoverProps) {
  const [open, setOpen] = useState(false);
  const [ports, setPorts] = useState<PortInfo[]>([]);
  const [portsError, setPortsError] = useState<string | null>(null);
  const [port, setPort] = useState("");
  const [debug, setDebug] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  // Close on a click outside or Escape.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  // Ports are read each time the popover opens, so a plugged board shows up.
  useEffect(() => {
    if (!open) return;
    let alive = true;
    api
      .listPorts()
      .then((list) => {
        if (!alive) return;
        setPorts(list);
        setPortsError(null);
      })
      .catch((e: unknown) => {
        if (alive) setPortsError(e instanceof Error ? e.message : String(e));
      });
    return () => {
      alive = false;
    };
  }, [open]);

  const chosen = port === "" ? null : port;
  const close = () => setOpen(false);

  return (
    <div ref={rootRef} className="relative">
      <Tooltip content="Залить на плату">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Залить на плату"
          aria-expanded={open}
          disabled={disabled}
          onClick={() => setOpen((v) => !v)}
        >
          <Upload />
        </Button>
      </Tooltip>

      {open && (
        <div
          role="dialog"
          aria-label="Заливка на плату"
          className="absolute left-0 top-full z-40 mt-2 w-72 rounded-xl border border-border bg-popover p-4 text-popover-foreground shadow-md"
        >
          <label className="mb-1 block text-xs text-muted-foreground" htmlFor="upload-port">
            Порт
          </label>
          <select
            id="upload-port"
            value={port}
            onChange={(e) => setPort(e.target.value)}
            className="mb-1 h-9 w-full rounded-lg border border-input bg-transparent px-2 text-sm"
          >
            <option value="">Авто</option>
            {ports.map((p) => (
              <option key={p.name} value={p.name}>
                {p.label}
              </option>
            ))}
          </select>
          {portsError && <div className="mb-2 text-xs text-destructive">{portsError}</div>}

          <button
            type="button"
            role="switch"
            aria-checked={debug}
            onClick={() => setDebug((v) => !v)}
            className="mb-3 flex w-full items-center justify-between rounded-lg px-2 py-2 text-sm hover:bg-accent"
          >
            <span>Отладка</span>
            <span
              aria-hidden="true"
              className={cn(
                "relative inline-flex h-5 w-9 items-center rounded-full transition-colors",
                debug ? "bg-primary" : "bg-muted-foreground/40",
              )}
            >
              <span
                className={cn(
                  "absolute size-4 rounded-full bg-white shadow transition-transform",
                  debug ? "translate-x-4" : "translate-x-0.5",
                )}
              />
            </span>
          </button>

          <Button
            className="w-full"
            onClick={() => {
              close();
              onUpload(chosen, debug);
            }}
          >
            <Upload />
            Залить
          </Button>

          <Separator className="my-3" />

          <Button
            variant="outline"
            className="w-full"
            onClick={() => {
              close();
              onFlash(chosen);
            }}
          >
            <Cpu />
            Прошить мастер
          </Button>
        </div>
      )}
    </div>
  );
}
