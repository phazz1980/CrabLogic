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
      <Tooltip key={itemMode} content={label} className="w-full justify-center">
        <button
          type="button"
          aria-label={label}
          aria-current={selected ? "page" : undefined}
          onClick={() => onModeChange(itemMode)}
          className="flex flex-col items-center gap-1 outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span
            className={cn(
              "flex h-8 w-14 items-center justify-center rounded-[4px] transition-colors",
              selected ? "bg-secondary text-secondary-foreground" : "text-muted-foreground hover:bg-accent/60",
            )}
          >
            <Icon className="size-5" />
          </span>
          <span className="text-[11px] leading-none">{label}</span>
        </button>
      </Tooltip>
    );
  };
  return (
    <nav
      aria-label="Разделы"
      className="flex w-16 shrink-0 flex-col items-center gap-2 border-r border-border bg-card py-3 text-card-foreground"
    >
      {ITEMS.filter((i) => i.mode !== "panel" && (i.mode !== "web" || webEnabled)).map(item)}

      <div className="mt-auto flex flex-col items-center gap-2">
        {ITEMS.filter((i) => i.mode === "panel").map(item)}
        <Tooltip content="Справка (скоро)" className="justify-center">
          <button
            type="button"
            aria-label="Справка"
            disabled
            className="flex flex-col items-center gap-1 text-muted-foreground opacity-40"
          >
            <span className="flex h-8 w-14 items-center justify-center rounded-[4px]">
              <CircleHelp className="size-5" />
            </span>
            <span className="text-[11px] leading-none">Справка</span>
          </button>
        </Tooltip>
      </div>
    </nav>
  );
}
