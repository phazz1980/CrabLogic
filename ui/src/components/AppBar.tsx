import { useEffect, useRef, useState } from "react";
import {
  CircleCheck,
  FilePlus,
  FolderOpen,
  Hammer,
  Menu,
  Play,
  Redo2,
  Save,
  Square,
  Undo2,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { Tooltip } from "@/components/ui/tooltip";
import type { Status } from "@crab/shared/api";
import type { ThemeControls } from "@/theme/useTheme";
import { SettingsPopover } from "@/components/SettingsPopover";
import { UploadPopover } from "@/components/UploadPopover";

/** The «Меню» button: a popover with the file actions, «Новый проект…» first. */
function FileMenu({ onNew, onOpen }: { onNew: () => void; onOpen: () => void }) {
  const [open, setOpen] = useState(false);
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

  const pick = (action: () => void) => {
    setOpen(false);
    action();
  };

  const itemClass =
    "flex w-full items-center justify-between gap-6 rounded-lg px-2 py-2 text-left text-sm hover:bg-accent";

  return (
    <div ref={rootRef} className="relative">
      <Button
        variant="ghost"
        size="icon"
        aria-label="Меню"
        aria-expanded={open}
        aria-haspopup="menu"
        onClick={() => setOpen((v) => !v)}
      >
        <Menu />
      </Button>

      {open && (
        <div
          role="menu"
          aria-label="Меню"
          className="absolute left-0 top-full z-40 mt-2 w-56 rounded-xl border border-border bg-popover p-2 text-popover-foreground shadow-md"
        >
          <button type="button" role="menuitem" className={itemClass} onClick={() => pick(onNew)}>
            <span className="flex items-center gap-2">
              <FilePlus className="size-4" />
              Новый проект…
            </span>
            <span className="text-xs text-muted-foreground">Ctrl+N</span>
          </button>
          <button type="button" role="menuitem" className={itemClass} onClick={() => pick(onOpen)}>
            <span className="flex items-center gap-2">
              <FolderOpen className="size-4" />
              Открыть проект…
            </span>
            <span className="text-xs text-muted-foreground">Ctrl+O</span>
          </button>
        </div>
      )}
    </div>
  );
}

export interface AppBarProps {
  status: Status | null;
  onNew: () => void;
  onOpen: () => void;
  onSave: () => void;
  onUndo: () => void;
  onRedo: () => void;
  theme: ThemeControls;
  /** A job (upload or flash) runs: the action buttons are off. */
  busy: boolean;
  onCheck: () => void;
  onBuild: () => void;
  onUpload: (port: string | null, debug: boolean) => void;
  onFlash: (port: string | null) => void;
  /** The simulation mode is on. */
  simOn: boolean;
  onToggleSim: () => void;
}

/** Top app bar: menu, file actions with tooltips, project name and settings. */
export function AppBar({
  status,
  onNew,
  onOpen,
  onSave,
  onUndo,
  onRedo,
  theme,
  busy,
  onCheck,
  onBuild,
  onUpload,
  onFlash,
  simOn,
  onToggleSim,
}: AppBarProps) {
  const name = status?.name ?? "Проект не открыт";
  const hasProject = status?.path != null;
  /** Check, build and upload need a loaded project, which may still have no file yet. */
  const projectLoaded = status?.name != null;
  const actionsOff = busy || !projectLoaded;

  return (
    <header className="flex h-12 shrink-0 items-center gap-1 border-b border-border bg-card px-2 text-card-foreground">
      <FileMenu onNew={onNew} onOpen={onOpen} />

      <Separator className="mx-1 h-6 w-px" />

      <Tooltip content="Открыть проект (Ctrl+O)">
        <Button variant="ghost" size="icon" aria-label="Открыть проект" onClick={onOpen}>
          <FolderOpen />
        </Button>
      </Tooltip>
      <Tooltip content="Сохранить (Ctrl+S)">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Сохранить"
          onClick={onSave}
          disabled={!status?.dirty || !hasProject}
        >
          <Save />
        </Button>
      </Tooltip>

      <Separator className="mx-1 h-6 w-px" />

      <Tooltip content="Отменить (Ctrl+Z)">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Отменить"
          onClick={onUndo}
          disabled={!status?.can_undo}
        >
          <Undo2 />
        </Button>
      </Tooltip>
      <Tooltip content="Повторить (Ctrl+Y)">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Повторить"
          onClick={onRedo}
          disabled={!status?.can_redo}
        >
          <Redo2 />
        </Button>
      </Tooltip>

      <Separator className="mx-1 h-6 w-px" />

      <Tooltip content="Проверить (F7)">
        <Button
          variant="ghost"
          size="icon"
          aria-label="Проверить"
          onClick={onCheck}
          disabled={actionsOff}
        >
          <CircleCheck />
        </Button>
      </Tooltip>
      <Tooltip content="Собрать модули">
        <Button variant="ghost" size="icon" aria-label="Собрать" onClick={onBuild} disabled={actionsOff}>
          <Hammer />
        </Button>
      </Tooltip>
      <Tooltip content={simOn ? "Остановить симуляцию" : "Симуляция"}>
        <Button
          variant="ghost"
          size="icon"
          aria-label={simOn ? "Остановить симуляцию" : "Симуляция"}
          aria-pressed={simOn}
          onClick={onToggleSim}
          disabled={!simOn && actionsOff}
          className={simOn ? "bg-accent" : undefined}
        >
          {simOn ? <Square /> : <Play />}
        </Button>
      </Tooltip>
      <UploadPopover disabled={actionsOff} onUpload={onUpload} onFlash={onFlash} />

      <div className="ml-3 min-w-0 flex-1 truncate text-sm font-medium" title={name}>
        {name}
      </div>

      <SettingsPopover theme={theme} />
    </header>
  );
}
