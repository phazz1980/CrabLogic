import type { DebugObservationMode } from "@/logic/debugObservation";
import { useCallback, useEffect, useRef, useState } from "react";
import { SettingsIcon } from "@/components/SettingsIcon";
import { DebugMuted } from "@/components/DebugMuted";
import {
  Activity,
  Check,
  ChevronRight,
  Download,
  Link2,
  LoaderCircle,
  Menu,
  Package,
  Play,
  Redo2,
  Save,
  Square,
  Table2,
  Timer,
  Undo2,
  Unlink,
  Upload,
  X,
} from "lucide-react";
import * as api from "@crab/shared/api";
import { CHECK_UPDATE_EVENT } from "@/components/UpdateNotice";
import type { ExampleOption, JobEvent, PortInfo, Status } from "@crab/shared/api";
import type { CheckReport } from "@crab/shared/checkreport";
import { PortPicker, linkOf } from "@/components/PortPicker";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import { groupExamples } from "@crab/shared/newproject";
import type { ThemeControls } from "@/theme/useTheme";
import type { SettingsTab } from "@/components/SettingsDialog";

/** One warning shown in the compact top-right notification list. */
export interface AppNotice {
  id: string;
  text: string;
  action?: { label: string; onClick: () => void };
  onDismiss?: () => void;
}

export interface CheckPopupState {
  state: "running" | "ok" | "error";
  report?: CheckReport;
  text?: string;
}

type MenuGroupId = "file" | "examples" | "view" | "edit" | "project" | "tags" | "help";

interface BurgerMenuProps {
  demoMode?: boolean;
  status: Status | null;
  busy: boolean;
  simOn: boolean;
  selectedPort: string | null;
  theme: ThemeControls;
  onNew: (example?: string) => void;
  onOpen: () => void;
  onOpenExample?: (id: string) => void;
  onSave: () => void;
  /** «Сохранить как…»; absent where it makes no sense (browser demo). */
  onSaveAs?: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onCheck: () => void;
  onBuild: () => void;
  onUpload: (port: string | null, forceMaster?: boolean) => void;
  onManualFlash: (port: string | null) => void;
  onPull: (port: string | null) => void;
  onToggleSim: () => void;
  onToggleFullscreen: () => void;
  onOpenSettings: (tab: SettingsTab) => void;
  onOpenWeb: () => void;
  onOpenHelp: (page: string) => void;
}

const ITEM_CLASS =
  "flex w-full items-center justify-between gap-5 rounded-md px-2.5 py-1.5 text-left text-sm hover:bg-accent hover:text-accent-foreground disabled:pointer-events-none disabled:opacity-45";

function MenuAction({
  label,
  shortcut,
  disabled,
  onClick,
}: {
  label: string;
  shortcut?: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button type="button" role="menuitem" disabled={disabled} onClick={onClick} className={ITEM_CLASS}>
      <span className="truncate">{label}</span>
      {shortcut && <span className="shrink-0 text-xs text-muted-foreground">{shortcut}</span>}
    </button>
  );
}

/** Cascading burger menu mirroring the 8 top-level groups of the egui editor. */
function BurgerMenu({
  demoMode = false,
  status,
  busy,
  simOn,
  selectedPort,
  theme,
  onNew,
  onOpen,
  onOpenExample,
  onSave,
  onSaveAs,
  onUndo,
  onRedo,
  onCheck,
  onBuild,
  onUpload,
  onManualFlash,
  onPull,
  onToggleSim,
  onToggleFullscreen,
  onOpenSettings,
  onOpenWeb,
  onOpenHelp,
}: BurgerMenuProps) {
  const [open, setOpen] = useState(false);
  const [activeGroup, setActiveGroup] = useState<MenuGroupId | null>(null);
  const [examples, setExamples] = useState<ExampleOption[]>([]);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const close = () => {
      setOpen(false);
      setActiveGroup(null);
    };
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) close();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        setActiveGroup(null);
      }
    };
    // Capture: the canvas stops the event. Blur: a click in the constructor frame stays there.
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("blur", close);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("blur", close);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    void api
      .newProjectOptions()
      .then((opts) => {
        if (alive) setExamples(opts.examples);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [open]);

  const pick = (action: () => void) => {
    setOpen(false);
    setActiveGroup(null);
    action();
  };

  const hasProject = status?.name != null;
  const hasPath = status?.path != null;
  const idle = !busy;

  const groups: { id: MenuGroupId; label: string }[] = [
    { id: "file", label: "Файл" },
    { id: "examples", label: "Примеры" },
    { id: "view", label: "Вид" },
    { id: "edit", label: "Правка" },
    { id: "project", label: "Проект" },
    { id: "tags", label: "Теги" },
    { id: "help", label: "Справка" },
  ];

  const renderSubmenu = (id: MenuGroupId) => {
    switch (id) {
      case "file":
        return (
          <>
            <MenuAction label="Новый проект…" shortcut="Ctrl+N" onClick={() => pick(onNew)} />
            <MenuAction
              label={demoMode ? "Загрузить .crab…" : "Открыть…"}
              shortcut="Ctrl+O"
              onClick={() => pick(onOpen)}
            />
            <MenuAction
              label={demoMode ? "Скачать .crab" : "Сохранить"}
              shortcut="Ctrl+S"
              disabled={demoMode ? !hasProject : !hasProject || !hasPath || !status?.dirty}
              onClick={() => pick(onSave)}
            />
            {onSaveAs && (
              <MenuAction label="Сохранить как…" shortcut="Ctrl+Shift+S" disabled={!hasProject} onClick={() => pick(onSaveAs)} />
            )}
            {!demoMode && (
              <>
                <MenuAction
                  label="Выгрузить из контроллера…"
                  disabled={!idle}
                  onClick={() => pick(() => onPull(selectedPort))}
                />
              </>
            )}
          </>
        );
      case "examples":
        return examples.length === 0 ? (
          <div className="px-2.5 py-1.5 text-xs text-muted-foreground">Примеры не найдены</div>
        ) : (
          <div className="max-h-72 overflow-y-auto">
            {groupExamples(examples).map(({ title, items }) => (
              <details key={title} className="group">
                <summary className="cursor-pointer rounded px-2.5 py-1.5 text-xs font-medium hover:bg-accent">{title}</summary>
                <div className="pl-2">
                  {items.map((ex) => (
                    <MenuAction
                      key={ex.id}
                      label={ex.name}
                      onClick={() => pick(() => (onOpenExample ? onOpenExample(ex.id) : onNew(ex.id)))}
                    />
                  ))}
                </div>
              </details>
            ))}
          </div>
        );
      case "view":
        return (
          <>
            <MenuAction label="На весь экран" shortcut="F11" onClick={() => pick(onToggleFullscreen)} />
            <MenuAction
              label={theme.dark ? "Тёмная тема: вкл" : "Тёмная тема: выкл"}
              onClick={() => pick(theme.toggleDark)}
            />
            <MenuAction label="Настройки оформления…" onClick={() => pick(() => onOpenSettings("editor"))} />
            <MenuAction label="Language / Язык…" onClick={() => pick(() => onOpenSettings("editor"))} />
          </>
        );
      case "edit":
        return (
          <>
            <MenuAction label="Отменить" shortcut="Ctrl+Z" disabled={!status?.can_undo} onClick={() => pick(onUndo)} />
            <MenuAction label="Повторить" shortcut="Ctrl+Y" disabled={!status?.can_redo} onClick={() => pick(onRedo)} />
          </>
        );
      case "project":
        return (
          <>
            <MenuAction
              label="Настройки МК…"
              disabled={!hasProject}
              onClick={() => pick(() => onOpenSettings("board"))}
            />
            <MenuAction label="Конструктор веб-интерфейса" disabled={!hasProject} onClick={() => pick(onOpenWeb)} />
            <MenuAction
              label="Пароль / Сохранение во флеш / Период цикла…"
              disabled={!hasProject}
              onClick={() => pick(() => onOpenSettings("project"))}
            />
            <Separator className="my-1" />
            <MenuAction label="Проверить" shortcut="F7" disabled={!hasProject || busy} onClick={() => pick(onCheck)} />
            <MenuAction label="Собрать модули" disabled={!hasProject || busy} onClick={() => pick(onBuild)} />
            {!demoMode && (
              <>
                <MenuAction
                  label="Залить проект"
                  shortcut="F5"
                  disabled={!hasProject || !idle}
                  onClick={() => pick(() => onUpload(selectedPort))}
                />
                <MenuAction
                  label="Принудительно обновить ядро и залить проект"
                  shortcut="Ctrl+F5"
                  disabled={!hasProject || !idle}
                  onClick={() => pick(() => onUpload(selectedPort, true))}
                />
                <MenuAction
                  label="Ручная прошивка ядра по USB…"
                  disabled={!hasProject || !idle || selectedPort?.startsWith("tcp:")}
                  onClick={() => pick(() => onManualFlash(selectedPort))}
                />
              </>
            )}
            <MenuAction
              label={simOn ? "Остановить симуляцию" : demoMode ? "Симуляция схемы" : "Симуляция схемы на ПК"}
              disabled={!simOn && (!hasProject || busy)}
              onClick={() => pick(onToggleSim)}
            />
          </>
        );
      case "tags":
        return (
          <div title="Функция появится позже">
            <MenuAction label="Перенести из проекта… (скоро)" disabled onClick={() => {}} />
          </div>
        );
      case "help":
        return (
          <>
            <MenuAction label="Справка…" onClick={() => pick(() => onOpenHelp("quickstart"))} />
            <MenuAction label="Что нового в этой версии" onClick={() => pick(() => onOpenHelp("news"))} />
            {!demoMode && (
              <MenuAction
                label="Проверить обновления"
                onClick={() => pick(() => window.dispatchEvent(new Event(CHECK_UPDATE_EVENT)))}
              />
            )}
            <Separator className="my-1" />
            <a
              href="https://t.me/Crablogic"
              target="_blank"
              rel="noreferrer"
              className={ITEM_CLASS}
              onClick={() => {
                setOpen(false);
                setActiveGroup(null);
              }}
            >
              Telegram: канал проекта
            </a>
            <a
              href="https://t.me/CrablogicChat"
              target="_blank"
              rel="noreferrer"
              className={ITEM_CLASS}
              onClick={() => {
                setOpen(false);
                setActiveGroup(null);
              }}
            >
              Telegram: чат пользователей
            </a>
          </>
        );
    }
  };

  return (
    <div ref={rootRef} className="relative">
      <Button
        variant="ghost"
        size="icon"
        aria-label="Меню"
        aria-expanded={open}
        aria-haspopup="menu"
        onClick={() => {
          setOpen((v) => !v);
          setActiveGroup("file");
        }}
      >
        <Menu />
      </Button>

      {open && (
        <div
          role="menu"
          aria-label="Меню"
          className="absolute left-0 top-full z-50 mt-1.5 flex rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-lg"
        >
          <div className="flex w-44 flex-col gap-0.5">
            {groups.map((g) => {
              const active = activeGroup === g.id;
              return (
                <button
                  key={g.id}
                  type="button"
                  role="menuitem"
                  onMouseEnter={() => setActiveGroup(g.id)}
                  onClick={() => setActiveGroup(g.id)}
                  className={cn(
                    ITEM_CLASS,
                    active && "bg-accent text-accent-foreground",
                  )}
                >
                  <span>{g.label}</span>
                  <ChevronRight className="size-3.5 text-muted-foreground" />
                </button>
              );
            })}
            <Separator className="my-1" />
            <button
              type="button"
              role="menuitem"
              onMouseEnter={() => setActiveGroup(null)}
              onClick={() => pick(() => onOpenSettings("editor"))}
              className={ITEM_CLASS}
            >
              <span>Настройки…</span>
              <SettingsIcon className="size-3.5 text-muted-foreground" />
            </button>
          </div>

          {activeGroup && (
            <div className="ml-1.5 flex w-64 flex-col gap-0.5 border-l border-border pl-1.5">
              {renderSubmenu(activeGroup)}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export interface AppBarProps {
  /** Browser demo mode served by `crablogic-server`: hides desktop/USB controls. */
  demoMode?: boolean;
  status: Status | null;
  boardName: string | null;
  port: string;
  onPortChange: (port: string) => void;
  theme: ThemeControls;
  onNew: (example?: string) => void;
  onOpen: () => void;
  onOpenExample?: (id: string) => void;
  onSave: () => void;
  /** «Сохранить как…»; absent where it makes no sense (browser demo). */
  onSaveAs?: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onOpenSettings: (tab: SettingsTab) => void;
  onToggleFullscreen: () => void;
  onOpenWeb: () => void;
  /** Opens the built-in help on the page with this id. */
  onOpenHelp: (page: string) => void;
  /** A job (upload or flash) runs: the action buttons are off. */
  busy: boolean;
  onCheck: () => void;
  onBuild: () => void;
  onUpload: (port: string | null, forceMaster?: boolean) => void;
  onManualFlash: (port: string | null) => void;
  job: JobEvent | null;
  checkPopup: CheckPopupState | null;
  onDismissCheck: () => void;
  /** Reads the project copy stored on the board into a new project. */
  onPull: (port: string | null) => void;
  /** The simulation mode is on. */
  simOn: boolean;
  onToggleSim: () => void;
  /** The debug link is connected. */
  debugOn: boolean;
  /** The debug link is being opened. */
  debugConnecting: boolean;
  debugObservationMode?: DebugObservationMode;
  debugObservationAvailable?: boolean;
  onDebugObservationMode?: (mode: DebugObservationMode) => void;
  /** The status line of the link, shown in the tooltip. */
  debugStatus: string;
  /** How many ports are forced by hand. */
  debugForced: number;
  /** Connect/disconnect on the selected link; the Shift modifier requests a fresh debug upload. */
  onToggleDebug: (port: string | null, force: boolean) => void;
  onReleaseDebug: () => void;
  /** The diagnostics window of the debug link is open. */
  diagOpen: boolean;
  onToggleDiag: () => void;
  /** The values window of the debug link is open. */
  valuesOpen: boolean;
  onToggleValues: () => void;
  /** Compact notifications shown in the top-right dropdown instead of full-width banners. */
  notices?: AppNotice[];
}

/** Top app bar matching the egui editor toolbar buttons and burger menu. */
export function AppBar({
  demoMode = false,
  status,
  boardName,
  port,
  onPortChange,
  theme,
  onNew,
  onOpen,
  onOpenExample,
  onSave,
  onSaveAs,
  onUndo,
  onRedo,
  onOpenSettings,
  onToggleFullscreen,
  onOpenWeb,
  onOpenHelp,
  busy,
  onCheck,
  onBuild,
  onUpload,
  onManualFlash,
  job,
  checkPopup,
  onDismissCheck,
  onPull,
  simOn,
  onToggleSim,
  debugOn,
  debugConnecting,
  debugObservationMode = "all",
  debugObservationAvailable = false,
  onDebugObservationMode,
  debugStatus,
  debugForced,
  onToggleDebug,
  onReleaseDebug,
  diagOpen,
  onToggleDiag,
  valuesOpen,
  onToggleValues,
  notices = [],
}: AppBarProps) {
  const [ports, setPorts] = useState<PortInfo[]>([]);
  const [scanningPorts, setScanningPorts] = useState(false);

  const scanPorts = useCallback(async () => {
    setScanningPorts(true);
    try {
      const list = await api.listPorts();
      setPorts(list);
    } catch {
      // Keep previous list if port scanning fails.
    } finally {
      setScanningPorts(false);
    }
  }, []);

  useEffect(() => {
    if (!demoMode) void scanPorts();
  }, [demoMode, scanPorts]);

  const hasFile = status?.path != null;
  /** Check, build and upload need a loaded project, which may still have no file yet. */
  const projectLoaded = status?.name != null;
  const actionsOff = busy || !projectLoaded;
  const selectedPort = linkOf(port);
  /** The master firmware goes over USB only. */

  const [showFinished, setShowFinished] = useState(true);
  useEffect(() => {
    setShowFinished(true);
    if (job?.state !== "ok") return;
    const timer = window.setTimeout(() => setShowFinished(false), 1800);
    return () => window.clearTimeout(timer);
  }, [job]);
  useEffect(() => {
    if (checkPopup?.state !== "ok" || checkPopup.report?.warnings.length) return;
    const timer = window.setTimeout(onDismissCheck, 1800);
    return () => window.clearTimeout(timer);
  }, [checkPopup, onDismissCheck]);
  return (
    <header className="relative flex h-12 shrink-0 items-center gap-1 border-b border-border bg-card px-2 text-card-foreground">
      <DebugMuted active={debugOn}>
      <BurgerMenu
        demoMode={demoMode}
        status={status}
        busy={busy}
        simOn={simOn}
        selectedPort={selectedPort}
        theme={theme}
        onNew={onNew}
        onOpen={onOpen}
        onOpenExample={onOpenExample}
        onSave={onSave}
        onSaveAs={onSaveAs}
        onUndo={onUndo}
        onRedo={onRedo}
        onCheck={onCheck}
        onBuild={onBuild}
        onUpload={onUpload}
        onManualFlash={onManualFlash}
        onPull={onPull}
        onToggleSim={onToggleSim}
        onToggleFullscreen={onToggleFullscreen}
        onOpenSettings={onOpenSettings}
        onOpenWeb={onOpenWeb}
        onOpenHelp={onOpenHelp}
      />

      <Tooltip content={demoMode ? "Скачать проект .crab (Ctrl+S)" : "Сохранить (Ctrl+S)"}>
        <Button
          variant="ghost"
          size="icon"
          aria-label={demoMode ? "Скачать проект .crab" : "Сохранить"}
          onClick={onSave}
          disabled={demoMode ? !projectLoaded : !status?.dirty || !hasFile}
        >
          {demoMode ? <Download /> : <Save />}
        </Button>
      </Tooltip>
      <Tooltip content="Отменить (Ctrl+Z)">
        <Button variant="ghost" size="icon" aria-label="Отменить" onClick={onUndo} disabled={!status?.can_undo}>
          <Undo2 />
        </Button>
      </Tooltip>
      <Tooltip content="Повторить (Ctrl+Y)">
        <Button variant="ghost" size="icon" aria-label="Повторить" onClick={onRedo} disabled={!status?.can_redo}>
          <Redo2 />
        </Button>
      </Tooltip>

      <Separator className="mx-1 h-6 w-px" />

      <Tooltip content="Настройки МК: плата, режим подключения, порты">
        <Button
          variant="ghost"
          size="sm"
          disabled={!projectLoaded}
          onClick={() => onOpenSettings("board")}
          className="h-8 max-w-44 truncate px-2 text-xs font-medium"
        >
          {boardName ?? "МК"}
        </Button>
      </Tooltip>

      <Separator className="mx-1 h-6 w-px" />

      {!demoMode && (
        <>
          <PortPicker ports={ports} port={port} scanning={scanningPorts} onPortChange={onPortChange} onScan={() => void scanPorts()} />
          <Separator className="mx-1 h-6 w-px" />
        </>
      )}

      <div className="relative flex">
        <Tooltip content="Проверить схему (F7)">
          <Button variant="ghost" size="icon" aria-label="Проверить" onClick={onCheck} disabled={actionsOff}>
            <Check />
          </Button>
        </Tooltip>
        {checkPopup && (
          <div role="status" className="absolute left-0 top-full z-[70] mt-1.5 w-60 rounded-[4px] border border-border bg-card p-2 text-xs shadow-lg">
            <div className="flex items-center justify-between gap-1">
              <strong className={checkPopup.state === "error" ? "text-destructive" : ""}>
                {checkPopup.state === "running" ? "Проверка схемы…" : checkPopup.state === "error" ? "Ошибки проверки" : "Проверка завершена"}
              </strong>
              {checkPopup.state !== "running" && (
                <Button variant="ghost" size="icon-sm" className="size-5" aria-label="Закрыть окно проверки" onClick={onDismissCheck}><X className="size-3" /></Button>
              )}
            </div>
            {checkPopup.state === "running" ? <LoaderCircle className="mt-1 size-3 animate-spin" /> : checkPopup.report ? (
              <div className="mt-1 flex gap-3 tabular-nums">
                <span className={checkPopup.report.errors.length ? "text-destructive" : "text-muted-foreground"}>Ошибок: {checkPopup.report.errors.length}</span>
                <span className={checkPopup.report.warnings.length ? "text-(--md-warning)" : "text-muted-foreground"}>Предупреждений: {checkPopup.report.warnings.length}</span>
              </div>
            ) : <p className="mt-1 max-h-24 overflow-auto break-words text-destructive">{checkPopup.text}</p>}
          </div>
        )}
      </div>
      {demoMode ? (
        <Tooltip content="Собрать WASM-модули листов">
          <Button variant="ghost" size="icon" aria-label="Собрать модули" onClick={onBuild} disabled={actionsOff}>
            <Package />
          </Button>
        </Tooltip>
      ) : (
        <>
          <div className="relative flex">
            <Tooltip content={job ? "" : "Залить проект (F5): проверить ядро и загрузить модули"}>
              <Button variant="ghost" size="icon" aria-label="Залить проект" onClick={() => onUpload(selectedPort)} disabled={actionsOff}>
                <Upload />
              </Button>
            </Tooltip>
            {job?.kind === "upload" && showFinished && (
              <div role="status" className="absolute left-0 top-full z-[70] mt-1.5 w-60 rounded-[4px] border border-border bg-card p-2 text-xs shadow-lg">
                <div className="flex items-center justify-between gap-1">
                  <strong className={job.state === "error" ? "text-destructive" : ""}>
                    {job.state === "ok" ? "Заливка завершена" : job.state === "error" ? "Ошибка заливки" : job.text}
                  </strong>
                  {job.state === "running" && job.percent != null && <span className="tabular-nums">{job.percent}%</span>}
                  {job.state === "error" && (
                    <Button variant="ghost" size="icon-sm" className="size-5" aria-label="Закрыть окно ошибки заливки" onClick={() => setShowFinished(false)}>
                      <X className="size-3" />
                    </Button>
                  )}
                </div>
                {job.state === "running" && (job.percent == null
                  ? <LoaderCircle className="mt-1 size-3 animate-spin" />
                  : <progress aria-label={job.text} value={job.percent} max={100} className="mt-1.5 block h-1.5 w-full accent-primary" />)}
                {job.state === "error" && <p className="mt-1 max-h-24 overflow-auto break-words text-destructive">{job.text}</p>}
              </div>
            )}
          </div>
          <Tooltip content="Выгрузить проект из контроллера: копия, которую заливка кладёт на плату">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Выгрузить из контроллера"
              onClick={() => onPull(selectedPort)}
              disabled={busy}
            >
              <Download />
            </Button>
          </Tooltip>
        </>
      )}

      <Separator className="mx-1 h-6 w-px" />

      <Tooltip content={simOn ? "Остановить симуляцию" : demoMode ? "Симуляция схемы" : "Симуляция схемы на ПК"}>
        <Button
          variant="ghost"
          size="icon"
          aria-label={simOn ? "Остановить симуляцию" : "Симуляция"}
          aria-pressed={simOn}
          onClick={onToggleSim}
          disabled={!simOn && actionsOff}
          className={simOn ? "bg-accent text-accent-foreground" : undefined}
        >
          {simOn ? <Square /> : <Play />}
        </Button>
      </Tooltip>
      </DebugMuted>
      {!demoMode && (
        <Tooltip
          content={
            debugConnecting
              ? "Выполняю действие с отладкой…"
              : `${debugOn ? `Отключиться от отладки · ${debugStatus}` : "Подключиться к отладке"}. Shift+щелчок или Shift+Enter: перезалить схему с отладкой`
          }
        >
          <Button
            variant="ghost"
            size="icon"
            aria-label={debugOn ? "Отключиться от отладки" : "Подключиться к отладке"}
            aria-pressed={debugOn}
            aria-keyshortcuts="Shift+Enter"
            onClick={(event) => onToggleDebug(selectedPort, event.shiftKey)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || !event.shiftKey) return;
              event.preventDefault();
              if (!event.repeat) onToggleDebug(selectedPort, true);
            }}
            disabled={debugConnecting || actionsOff}
            className={debugOn ? "bg-accent text-accent-foreground" : undefined}
          >
            {debugConnecting ? <LoaderCircle className="animate-spin" /> : debugOn ? <Unlink /> : <Link2 />}
          </Button>
        </Tooltip>
      )}
      {debugOn && (
        <select
          aria-label="Режим наблюдения"
          title={debugObservationAvailable ? "Ограничить сбор значений; схема продолжает выполняться полностью" : "Требуется новое ядро и модуль с отладкой"}
          className="h-7 max-w-[145px] rounded-[4px] border border-input bg-background px-1.5 text-xs"
          value={debugObservationMode}
          disabled={!debugObservationAvailable}
          onChange={e => onDebugObservationMode?.(e.target.value as DebugObservationMode)}
        >
          <option value="all">Вся схема</option>
          <option value="sheet">Текущий лист</option>
          <option value="point">Выбранные сигналы</option>
        </select>
      )}
      {debugOn && (
        <Tooltip content="Значения: входы и переменные, смотреть, записывать и форсировать">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Значения"
            aria-pressed={valuesOpen}
            onClick={onToggleValues}
            className={cn(valuesOpen && "bg-accent text-accent-foreground")}
          >
            <Table2 />
          </Button>
        </Tooltip>
      )}
      {debugOn && (
        <Tooltip content="Диагностика: время цикла программы и листов, максимум с начала работы">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Диагностика"
            aria-pressed={diagOpen}
            onClick={onToggleDiag}
            className={cn(diagOpen && "bg-accent text-accent-foreground")}
          >
            <Timer />
          </Button>
        </Tooltip>
      )}
      {debugOn && (
        <Tooltip content="Графики: осциллограф сигналов в реальном времени">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Графики"
            onClick={() =>
              void import("@tauri-apps/api/core").then(({ invoke }) => invoke("open_plot", { port: null }))
            }
          >
            <Activity />
          </Button>
        </Tooltip>
      )}
      {debugOn && debugForced > 0 && (
        <Tooltip content="Снять все форсировки">
          <Button variant="ghost" size="sm" className="h-6 px-2 text-xs" aria-label="Снять все" onClick={onReleaseDebug}>
            Снять все
          </Button>
        </Tooltip>
      )}

      <div className="ml-auto flex min-w-0 items-center justify-end gap-2">
        {debugOn && (
          <div
            role="status"
            className="flex min-w-0 items-center gap-2 rounded-md border border-[#8a4200] bg-[#ffb74d] px-2.5 py-1 text-xs text-[#301700]"
          >
            <span aria-hidden="true" className="size-2 shrink-0 rounded-full bg-[#301700]" />
            <strong className="shrink-0 uppercase tracking-wide">Режим отладки</strong>
            <span className="hidden truncate sm:inline">Схема заблокирована</span>
          </div>
        )}
        {demoMode && (
          <DebugMuted active={debugOn}>
            <div className="flex items-center gap-2">
              <span className="shrink-0 rounded-full border border-primary/40 bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary">
                Демо
              </span>
              <a
                href="/"
                className="shrink-0 rounded-md border border-border px-2.5 py-1 text-xs font-medium text-foreground transition-colors hover:bg-accent"
              >
                Скачать программу
              </a>
            </div>
          </DebugMuted>
        )}
      </div>

      {notices.length > 0 && (
        <div
          role="region"
          aria-label="Уведомления"
          className="pointer-events-none absolute right-2 top-full z-50 mt-2 flex w-80 max-w-[calc(100vw-1rem)] flex-col gap-1.5"
        >
          {notices.map((n) => (
            <div
              key={n.id}
              role="status"
              className="pointer-events-auto rounded-md border border-amber-500/40 bg-card/85 p-2.5 text-xs text-card-foreground shadow-lg backdrop-blur-sm transition-opacity hover:bg-card"
            >
              <div className="flex items-start gap-2">
                <div className="min-w-0 flex-1 leading-snug">{n.text}</div>
                {n.onDismiss && (
                  <button
                    type="button"
                    aria-label="Закрыть уведомление"
                    title="Закрыть"
                    className="shrink-0 rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground"
                    onClick={n.onDismiss}
                  >
                    <X className="size-3.5" />
                  </button>
                )}
              </div>
              {n.action && (
                <div className="mt-2 flex justify-end">
                  <button
                    type="button"
                    className="rounded border border-border px-2 py-0.5 hover:bg-accent"
                    onClick={n.action.onClick}
                  >
                    {n.action.label}
                  </button>
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </header>
  );
}
