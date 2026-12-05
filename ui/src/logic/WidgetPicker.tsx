import { useMemo } from "react";
import type { WidgetChoice } from "@crab/shared/api";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface WidgetPickerProps {
  widgets: WidgetChoice[];
  onPick: (id: string) => void;
  onClose: () => void;
}

/** Window with the widgets of the web page or the screens, in nested lists by page or screen. */
export function WidgetPicker({ widgets, onPick, onClose }: WidgetPickerProps) {
  const groups = useMemo(() => {
    const map = new Map<string, WidgetChoice[]>();
    for (const w of widgets) map.set(w.group, [...(map.get(w.group) ?? []), w]);
    return [...map].sort(([a], [b]) => a.localeCompare(b, "ru", { numeric: true }));
  }, [widgets]);
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/30" onMouseDown={onClose}>
      <Card className="max-h-[70vh] w-80 overflow-auto shadow-lg" onMouseDown={(e) => e.stopPropagation()}>
        <CardHeader className="px-2.5 py-1.5">
          <CardTitle className="text-sm">Выберите виджет</CardTitle>
        </CardHeader>
        <CardContent className="space-y-1 p-1.5 pt-0">
          {groups.map(([group, list]) => (
            <details key={group} open className="rounded-md border border-border">
              <summary className="cursor-pointer px-2 py-1 text-xs font-medium text-muted-foreground">
                {group} <span className="text-[11px]">({list.length})</span>
              </summary>
              {list.map((w) => (
                <button
                  key={w.id}
                  type="button"
                  className="block w-full truncate px-3 py-0.5 text-left text-xs hover:bg-accent/60"
                  onClick={() => onPick(w.id)}
                >
                  {w.title}
                </button>
              ))}
            </details>
          ))}
        </CardContent>
      </Card>
    </div>
  );
}
