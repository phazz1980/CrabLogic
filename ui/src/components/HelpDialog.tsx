import { useEffect, useState } from "react";
import { X } from "lucide-react";
import * as api from "@crab/shared/api";
import type { HelpPage } from "@crab/shared/api";
import { Markdown } from "@/components/Markdown";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";

/** Id of the help page a link points to (`help:<page>#<anchor>`), or null for other links. */
function pageOf(href: string): string | null {
  return href.startsWith("help:") ? href.slice("help:".length).split("#")[0] : null;
}

export interface HelpDialogProps {
  /** The page to open first. */
  page: string;
  onClose: () => void;
}

/** The built-in help: the list of pages on the left, the chosen page on the right. */
export function HelpDialog({ page, onClose }: HelpDialogProps) {
  const [pages, setPages] = useState<HelpPage[]>([]);
  const [current, setCurrent] = useState(page);
  /** The text of the page last loaded; the page is shown once its text matches `current`. */
  const [loaded, setLoaded] = useState<{ id: string; text: string } | { id: string; error: string } | null>(null);

  useEffect(() => {
    api.helpPages().then(setPages).catch((e) => console.error(e));
  }, []);

  useEffect(() => {
    let alive = true;
    api
      .helpPage(current)
      .then((text) => alive && setLoaded({ id: current, text }))
      .catch((e) => alive && setLoaded({ id: current, error: String(e) }));
    return () => {
      alive = false;
    };
  }, [current]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const ready = loaded?.id === current ? loaded : null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <Card role="dialog" aria-modal="true" aria-labelledby="help-title" className="flex h-[80vh] w-full max-w-3xl flex-col">
        <CardHeader className="flex flex-row items-center justify-between space-y-0 pb-2">
          <CardTitle id="help-title" className="text-base font-medium">
            Справка
          </CardTitle>
          <Button type="button" variant="ghost" size="icon" aria-label="Закрыть" onClick={onClose}>
            <X className="size-4" />
          </Button>
        </CardHeader>

        <CardContent className="flex min-h-0 flex-1 gap-2">
          <nav aria-label="Страницы справки" className="w-44 shrink-0 space-y-0.5 overflow-y-auto">
            {pages.map((p) => (
              <button
                key={p.id}
                type="button"
                onClick={() => setCurrent(p.id)}
                className={cn(
                  "block w-full rounded px-2 py-0.5 text-left text-xs hover:bg-accent/60",
                  p.id === current && "bg-accent font-medium",
                )}
              >
                {p.title}
              </button>
            ))}
          </nav>

          <div key={current} className="selectable min-w-0 flex-1 overflow-y-auto pr-1">
            {ready && "text" in ready && (
              <Markdown
                text={ready.text}
                onLink={(href) => {
                  const id = pageOf(href);
                  if (id) setCurrent(id);
                }}
              />
            )}
            {ready && "error" in ready && <p className="text-xs text-destructive">{ready.error}</p>}
          </div>
        </CardContent>
      </Card>
    </div>
  );
}
