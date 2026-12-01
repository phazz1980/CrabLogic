import { useMemo, useState } from "react";
import type { LogicView, ViewPort } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { signalColor } from "@crab/shared/logic/ports";
import { linkCandidates, type LinkCandidate } from "@/logic/sheetRefs";
import { tabLabel } from "@crab/shared/logic/sheets";

export interface LinkSheetDialogProps {
  view: LogicView;
  block: string;
  port: ViewPort;
  side: "in" | "out";
  /** Links the chosen port: `from` is always the output, `to` the input. */
  onLink: (from: string, to: string) => void;
  onClose: () => void;
}

/** Window of the port menu «Соединить с блоком на другом листе…»: a searchable list by sheet. */
export function LinkSheetDialog({ view, block, port, side, onLink, onClose }: LinkSheetDialogProps) {
  const [query, setQuery] = useState("");
  const all = useMemo(() => linkCandidates(view, block, port, side), [view, block, port, side]);
  const q = query.trim().toLowerCase();
  const shown = q ? all.filter((c) => c.ref.toLowerCase().includes(q) || c.label.toLowerCase().includes(q)) : all;
  const bySheet = new Map<number, LinkCandidate[]>();
  for (const c of shown) bySheet.set(c.sheet, [...(bySheet.get(c.sheet) ?? []), c]);
  const own = `${block}.${port.name}`;

  const choose = (c: LinkCandidate) => {
    if (side === "out") onLink(own, c.ref);
    else onLink(c.ref, own);
    onClose();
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
      <Card role="dialog" aria-modal="true" aria-labelledby="link-sheet-title" className="flex max-h-[80vh] w-full max-w-md flex-col">
        <CardHeader>
          <CardTitle id="link-sheet-title" className="text-base">
            {side === "out" ? `${own} → вход на другом листе` : `Выход на другом листе → ${own}`}
          </CardTitle>
        </CardHeader>
        <CardContent className="flex min-h-0 flex-col gap-2">
          <input
            autoFocus
            aria-label="Поиск порта"
            placeholder="Поиск: блок или порт"
            className="h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div className="min-h-0 flex-1 overflow-y-auto text-sm">
            {all.length === 0 && (
              <p className="py-4 text-center text-muted-foreground">
                На других листах нет подходящих {side === "out" ? "входов" : "выходов"}.
              </p>
            )}
            {[...bySheet].map(([sheet, list]) => (
              <div key={sheet} className="mb-2">
                <div className="sticky top-0 bg-card py-1 text-xs font-semibold text-muted-foreground">
                  Плата {tabLabel(sheet, view.sheets.find((s) => s.number === sheet))}
                </div>
                {list.map((c) => (
                  <button
                    key={c.ref}
                    type="button"
                    className="flex w-full items-center gap-2 rounded px-2 py-1 text-left hover:bg-accent"
                    title={c.linked ? `Сейчас соединён с ${c.linked} — связь заменится` : undefined}
                    onClick={() => choose(c)}
                  >
                    <span className="size-2 shrink-0 rounded-full" style={{ background: signalColor(c.ty) ?? "var(--md-outline)" }} />
                    <span className="min-w-0 flex-1 truncate">{c.ref}</span>
                    {c.linked && <span className="shrink-0 text-xs text-[var(--md-warning)]">← {c.linked}</span>}
                  </button>
                ))}
              </div>
            ))}
          </div>
          <div className="flex justify-end">
            <Button type="button" variant="ghost" size="sm" onClick={onClose}>
              Отмена
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>
  );
}
