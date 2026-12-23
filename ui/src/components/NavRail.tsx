import { CircleHelp, Globe, Monitor, PanelsTopLeft, Workflow, type LucideIcon } from "lucide-react";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

/** The centre view: the logic canvas, the panel (shield), or a built-in web page. */
export type Mode = "logic" | "panel" | "screens" | "web";

const ITEMS: { mode: Mode; label: string; icon: LucideIcon }[] = [
  { mode: "logic", label: "Логика", icon: Workflow },
  { mode: "panel", label: "Щит", icon: PanelsTopLeft },
  { mode: "screens", label: "Дисплеи", icon: Monitor },
  { mode: "web", label: "Веб", icon: Globe },
];

export interface NavRailProps {
  mode: Mode;
  onModeChange: (mode: Mode) => void;
  webEnabled?: boolean;
}

/** Left navigation rail: switches between the logic, panel (shield) and built-in web views. */
export function NavRail({ mode, onModeChange, webEnabled = false }: NavRailProps) {
  const item = ({ mode: itemMode, label, icon: Icon }: (typeof ITEMS)[number]) => {
    const selected = itemMode === mode;
    return (
      <Tooltip key={itemMode} content={label} align="start" className="w-full justify-center">
        <button
          type="button"
          aria-label={label}
          data-debug-panel-nav={itemMode === "web" || itemMode === "logic" ? "" : undefined}
          aria-current={selected ? "page" : undefined}
          onClick={() => onModeChange(itemMode)}
          className={cn(
            "flex size-8 items-center justify-center rounded-[4px] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring",
            selected ? "bg-secondary text-secondary-foreground" : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
          )}
        >
          <Icon className="size-4" />
        </button>
      </Tooltip>
    );
  };
  return (
    <nav
      aria-label="Разделы"
      className="flex w-10 shrink-0 flex-col items-center gap-1.5 border-r border-border bg-card py-2 text-card-foreground"
    >
      {ITEMS.filter((i) => i.mode !== "panel" && (i.mode !== "web" || webEnabled)).map(item)}

      <div className="mt-auto flex flex-col items-center gap-1.5">
        {ITEMS.filter((i) => i.mode === "panel").map(item)}
        <Tooltip content="Справка (скоро)" align="start" className="justify-center">
          <button
            type="button"
            aria-label="Справка"
            disabled
            className="flex size-8 items-center justify-center rounded-[4px] text-muted-foreground opacity-40"
          >
            <CircleHelp className="size-4" />
          </button>
        </Tooltip>
      </div>
    </nav>
  );
}
