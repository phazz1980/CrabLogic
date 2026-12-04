import { useState } from "react";
import { ChevronDown, ChevronUp, CircleX, TriangleExclamationPoint, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { reportRows, reportSummary, type CheckReport } from "@crab/shared/checkreport";
import { cn } from "@/lib/utils";

export interface CheckPanelProps {
  report: CheckReport;
  /** Finds a block on the canvas. */
  onFocusBlock: (id: string) => void;
  onClose: () => void;
}

/** Bottom panel under the canvas with the errors (red) and warnings (orange) of the last check or build. */
export function CheckPanel({ report, onFocusBlock, onClose }: CheckPanelProps) {
  const [open, setOpen] = useState(true);
  const rows = reportRows(report);

  return (
    <section
      aria-label={report.title}
      className="flex shrink-0 flex-col border-t border-border bg-card text-card-foreground"
    >
      <header className="flex h-9 items-center gap-2 px-3">
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
          className="flex min-w-0 flex-1 items-center gap-2 text-left text-sm font-medium"
        >
          {open ? <ChevronDown className="size-4" /> : <ChevronUp className="size-4" />}
          <span>{report.title}</span>
          <span className="truncate text-xs font-normal text-muted-foreground">
            {reportSummary(report)}
          </span>
        </button>
        <span className="shrink-0 text-xs text-destructive">{report.errors.length}</span>
        <span className="shrink-0 text-xs text-(--md-warning)">{report.warnings.length}</span>
        <Button variant="ghost" size="icon-sm" aria-label="Скрыть панель проверки" onClick={onClose}>
          <X />
        </Button>
      </header>

      {open && (
        <ul className="selectable max-h-40 overflow-y-auto border-t border-border px-2 py-1 text-sm">
          {rows.map(({ kind, item }, index) => {
            const Icon = kind === "error" ? CircleX : TriangleExclamationPoint;
            const label = (
              <>
                <Icon
                  className={cn(
                    "mt-0.5 size-4 shrink-0",
                    kind === "error" ? "text-destructive" : "text-(--md-warning)",
                  )}
                  aria-hidden="true"
                />
                <span className="min-w-0 flex-1 break-words text-left">{item.text}</span>
              </>
            );
            return (
              <li key={`${kind}-${index}`}>
                {item.block ? (
                  <button
                    type="button"
                    onClick={() => onFocusBlock(item.block as string)}
                    title="Найти блок на листе"
                    className="flex w-full items-start gap-2 rounded-md px-2 py-1 hover:bg-accent"
                  >
                    {label}
                  </button>
                ) : (
                  <div className="flex w-full items-start gap-2 px-2 py-1">{label}</div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
