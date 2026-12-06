import { useEffect, useRef, useState } from "react";
import { SettingsIcon } from "@/components/SettingsIcon";
import { Check, Moon, Sun } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import { SEEDS, toHex } from "@crab/shared/theme/material";
import type { ThemeControls } from "@/theme/useTheme";

/** Settings button with a small popover: light/dark switch and the seed colour picker. */
export function SettingsPopover({ theme }: { theme: ThemeControls }) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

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

  return (
    <div ref={rootRef} className="relative">
      <Tooltip content="Настройки оформления" align="end">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Настройки оформления"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          <SettingsIcon />
        </Button>
      </Tooltip>

      {open && (
        <div
          role="dialog"
          aria-label="Оформление"
          className="absolute right-0 top-full z-40 mt-2 w-64 rounded-xl border border-border bg-popover p-4 text-popover-foreground shadow-md"
        >
          <div className="mb-3 text-sm font-medium">Оформление</div>

          <button
            type="button"
            onClick={theme.toggleDark}
            className="flex w-full items-center justify-between rounded-lg px-2 py-2 text-sm hover:bg-accent"
          >
            <span className="flex items-center gap-2">
              {theme.dark ? <Moon className="size-4" /> : <Sun className="size-4" />}
              Тёмная тема
            </span>
            <span
              aria-hidden="true"
              className={cn(
                "relative inline-flex h-5 w-9 items-center rounded-full transition-colors",
                theme.dark ? "bg-primary" : "bg-muted-foreground/40",
              )}
            >
              <span
                className={cn(
                  "absolute size-4 rounded-full bg-white shadow transition-transform",
                  theme.dark ? "translate-x-4" : "translate-x-0.5",
                )}
              />
            </span>
          </button>

          <Separator className="my-3" />

          <div className="mb-2 px-2 text-xs text-muted-foreground">Цвет темы</div>
          <div className="grid grid-cols-6 gap-2 px-1">
            {SEEDS.map((seed, index) => {
              const selected = index === theme.seed;
              return (
                <button
                  key={seed.name}
                  type="button"
                  title={seed.name}
                  aria-label={seed.name}
                  aria-pressed={selected}
                  onClick={() => theme.setSeed(index)}
                  style={{ backgroundColor: toHex(seed.color) }}
                  className={cn(
                    "flex size-7 items-center justify-center rounded-full outline-none transition-transform hover:scale-110 focus-visible:ring-2 focus-visible:ring-ring",
                    selected && "ring-2 ring-foreground ring-offset-2 ring-offset-popover",
                  )}
                >
                  {selected && <Check className="size-4 text-white" />}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
