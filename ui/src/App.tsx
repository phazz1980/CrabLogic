import { flushWebDesigner, wantWidget } from "@crab/shared/components/designerLink";
import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "@crab/shared/api";
import type { DebugFrame, DebugText, DebugValue, DiagInfo, JobEvent, Status, Tree } from "@crab/shared/api";
import { reportFromBuildError, reportFromCheck, reportSummary, type CheckReport } from "@crab/shared/checkreport";
import { AppBar, type AppNotice } from "@/components/AppBar";
import { createSidebarSections, SidebarSectionScope } from "@/components/collapseGroups";
import { BoardEditorDialog } from "@/components/BoardEditorDialog";
import { BottomPanel, type LogEntry } from "@/components/BottomPanel";
import { DiagnosticJournal } from "@/components/DiagnosticJournal";
import { DiagnosticsWindow } from "@/components/DiagnosticsWindow";
import { DebugMuted, DebugReadPanel } from "@/components/DebugMuted";
import { ValuesWindow } from "@/components/ValuesWindow";
import { usePanelPins } from "@/components/panelPins";
import { NavRail, type Mode } from "@/components/NavRail";
import { HelpDialog } from "@/components/HelpDialog";
import { NewProjectDialog } from "@/components/NewProjectDialog";
import { OpenDialog } from "@/components/OpenDialog";
import { PasswordDialog } from "@/components/PasswordDialog";
import { ProjectPanel } from "@/components/ProjectPanel";
import { SettingsDialog, type SettingsTab } from "@/components/SettingsDialog";
import { SidePanel } from "@/components/SidePanel";
import { StatusBar, type StatusMessage } from "@/components/StatusBar";
import { TelemetryConsentDialog } from "@/components/TelemetryConsentDialog";
import { UpdateNotice } from "@/components/UpdateNotice";
import { Toast } from "@/components/Toast";
import { WebFrame } from "@/components/WebFrame";
import type { SimSetFn } from "@/logic/simContext";
import { setSimFrame } from "@/logic/simStore";
import { debugToSimFrame } from "@crab/shared/debugFrame";
import { DebugPlayback } from "@/debugPlayback";
import { isWrongPassword, needsPassword } from "@crab/shared/pullPassword";
import { BlockDialog } from "@/logic/BlockDialog";
import { CheckPanel } from "@/logic/CheckPanel";
import { LogicCanvas } from "@/logic/LogicCanvas";
import type { DebugObservationMode } from "@/logic/debugObservation";
import { loadLogicZoom, saveLogicZoom, type LogicZoomChoice } from "@/logic/defaultZoom";
import type { FocusRequest, FocusTarget } from "@crab/shared/logic/tags";
import { PanelView } from "@/panel/PanelView";
import type { PanelGroup, PanelSelection } from "@crab/shared/panel/selection";
import { usePanelData, type PanelData } from "@/panel/usePanel";
import { matchAppShortcut } from "@/shortcuts";
import { useDebugChanges } from "@/components/DebugChanges";
import { runDebugActivation } from "@/debugActivation";
import { useTheme } from "@/theme/useTheme";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

/** Shown once when the debug link or the simulation starts: the schema is read-only meanwhile. */
const DEBUG_LOCK_NOTICE = "Правка схемы заблокирована, пока идёт отладка.";
const SIM_LOCK_NOTICE = "Правка схемы заблокирована, пока идёт симуляция.";

/** A debug frame without its ports: the part the buttons and the status show. */
type DebugInfo = Omit<DebugFrame, "ports" | "diag" | "values" | "texts">;

function firmwareWarning(mismatch: NonNullable<DebugFrame["firmware_mismatch"]>): string {
  return "Версии мастер-прошивки отличаются: на плате" + " " + mismatch.board + ", " + "в CrabLogic" + " " + mismatch.bundled + ".";
}

function safeModeWarning(safe: NonNullable<DebugFrame["safe_mode"]>): string {
  const trip = safe.trip?.startsWith("scan:")
    ? ` (сработал сторож шага ${safe.trip.slice(5)} мс)`
    : "";
  return `Плата в безопасном режиме после ${safe.bad_boots} сбоев подряд${trip}: модули остановлены, значения не обновляются. Перезагрузите плату или залейте схему заново.`;
}

export interface CentreAreaProps {
  mode: Mode;
  projectGeneration: number;
  replacingProject: boolean;
  debugFocus?: boolean;
  debugObservationMode?: DebugObservationMode;
  debugObservationAvailable?: boolean;
  onDebugObservationMode?: (mode: DebugObservationMode) => void;
  onOpenDebugParams?: (id: string) => void;
  revision: number;
  onReload: () => Promise<void>;
  onOpenProperties: (id: string) => void;
  sheet: number;
  onSheetChange: (sheet: number) => void;
  focus: FocusRequest | null;
  onFocusMissed: () => void;
  /** The last check or build report; its panel sits under the canvas. */
  report: CheckReport | null;
  onFocusBlock: (id: string) => void;
  onCloseReport: () => void;
  panel: PanelData;
  panelIndex: number;
  onPanelIndexChange: (index: number) => void;
  panelSelected: PanelSelection;
  onPanelSelect: (sel: PanelSelection) => void;
  panelGroup: PanelGroup | null;
  onPanelGroup: (group: PanelGroup | null) => void;
  onPanelEdited: (next?: PanelSelection) => void;
  onPanelError: (e: unknown) => void;
  onPanelNotice: (text: string) => void;
  /** The simulation frame while the mode is on, else null. */
  /** The simulation mode is on (its frames come from simStore). */
  simOn: boolean;
  onSimSet: SimSetFn;
  /** A mark of a link to a page widget: open the «Веб» or «Экраны» view. */
  onOpenPage: (page: "web" | "screens", widget?: string) => void;
  /** Active colour mode from the app theme state. */
  dark: boolean;
  defaultZoom: LogicZoomChoice;
}

/** Centre area: the logic canvas with the check panel, a built-in web page, or the panel sheets. */
function CentreArea({
  mode,
  projectGeneration,
  replacingProject,
  debugFocus = false,
  debugObservationMode = "all",
  debugObservationAvailable = false,
  onDebugObservationMode,
  onOpenDebugParams,
  revision,
  onReload,
  onOpenProperties,
  sheet,
  onSheetChange,
  focus,
  onFocusMissed,
  report,
  onFocusBlock,
  onCloseReport,
  panel,
  panelIndex,
  onPanelIndexChange,
  panelSelected,
  onPanelSelect,
  panelGroup,
  onPanelGroup,
  onPanelEdited,
  onPanelError,
  onPanelNotice,
  simOn,
  onSimSet,
  onOpenPage,
  dark,
  defaultZoom,
}: CentreAreaProps) {
  if (mode === "logic") {
    const hasRows = report != null && report.errors.length + report.warnings.length > 0;
  return (
      <main className="flex min-h-0 min-w-0 flex-1 flex-col">
        <LogicCanvas
          debugOn={debugFocus}
          debugObservationMode={debugObservationMode}
          debugObservationAvailable={debugObservationAvailable}
          onDebugObservationMode={onDebugObservationMode}
          onOpenDebugParams={onOpenDebugParams}
          revision={revision}
          onReload={onReload}
          onOpenProperties={onOpenProperties}
          sheet={sheet}
          onSheetChange={onSheetChange}
          focus={focus}
          onFocusMissed={onFocusMissed}
          simOn={simOn}
          onSimSet={onSimSet}
          onOpenPage={onOpenPage}
          dark={dark}
          defaultZoom={defaultZoom}
        />
        {report && hasRows && (
          <DebugMuted active={debugFocus}>
            <CheckPanel report={report} onFocusBlock={onFocusBlock} onClose={onCloseReport} />
          </DebugMuted>
        )}
      </main>
    );
  }
  if (mode === "screens" || mode === "web") {
    if (replacingProject) {
      return <main role="status" className="flex min-w-0 flex-1 items-center justify-center text-sm text-muted-foreground">Открываю проект…</main>;
    }
    const path = mode === "screens" ? "/screens" : "/designer";
    return <WebFrame key={mode + ":" + projectGeneration} path={path} designer revision={revision} onSet={onSimSet} />;
  }
  return (
    <PanelView
      data={panel}
      index={panelIndex}
      onIndexChange={onPanelIndexChange}
      selection={panelSelected}
      group={panelGroup}
      onGroup={onPanelGroup}
      revision={revision}
      onSelect={onPanelSelect}
      onEdited={onPanelEdited}
      onError={onPanelError}
      onNotice={onPanelNotice}
    />
  );
}

export default function App() {
  const demoMode = api.isServer();
  const demoFileInput = useRef<HTMLInputElement>(null);
  const theme = useTheme();
  const [logicZoom, setLogicZoom] = useState<LogicZoomChoice>(() => loadLogicZoom());
  const changeLogicZoom = useCallback((next: LogicZoomChoice) => {
    saveLogicZoom(next);
    setLogicZoom(next);
  }, []);
  /** Pinned (docked) or auto-hiding state of the two side panels. */
  const { leftPinned, rightPinned, setLeftPinned, setRightPinned } = usePanelPins();
  const [mode, setMode] = useState<Mode>("logic");
  const modeRef = useRef(mode);
  modeRef.current = mode;
  const modeChange = useRef(0);
  const projectSwitch = useRef(false);
  // The embedded documents and sidebar memory share the same project lifetime.
  const [{ projectGeneration, sidebarSections }, nextProjectGeneration] = useReducer(
    (current: { projectGeneration: number; sidebarSections: ReturnType<typeof createSidebarSections> }) => ({
      projectGeneration: current.projectGeneration + 1,
      sidebarSections: createSidebarSections(),
    }),
    undefined,
    () => ({ projectGeneration: 0, sidebarSections: createSidebarSections() }),
  );
  const [replacingProject, setReplacingProject] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [tree, setTree] = useState<Tree | null>(null);
  const [treeError, setTreeError] = useState<string | null>(null);
  const [message, setMessage] = useState<StatusMessage | null>(null);
  const [openDialogVisible, setOpenDialogVisible] = useState(false);
  const [newProjectVisible, setNewProjectVisible] = useState(false);
  /** Example picked in the «Примеры» menu for the «Новый проект» dialog, or null. */
  const [newProjectExample, setNewProjectExample] = useState<string | null>(null);
  /** The password asked for the board copy (`error`: the refused try), or null when the dialog is closed. */
  const [passwordAsk, setPasswordAsk] = useState<{ error: string } | null>(null);
  /** Resolves the pending password question: the typed password, or null when cancelled. */
  const passwordReply = useRef<((password: string | null) => void) | null>(null);
  /** The help page to show, or null when the help is closed. */
  const [helpPage, setHelpPage] = useState<string | null>(null);
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  const [boardEditorId, setBoardEditorId] = useState<string | null | undefined>(undefined);
  const [autosaveMinutes, setAutosaveMinutes] = useState(2);
  /** Bumped after every change of the project; views re-read what they show. */
  const [revision, setRevision] = useState(0);
  /** The block whose settings window is open (double click, «Свойства…»), or null. */
  const [propertiesBlock, setPropertiesBlock] = useState<string | null>(null);
  /** The sheet shown on the logic canvas; the tree drops onto it. */
  const [sheet, setSheet] = useState(1);
  /** A request from the tree to find a block on the canvas. */
  const [focus, setFocus] = useState<FocusRequest | null>(null);
  const focusCount = useRef(0);
  /** The last check or build result, shown under the canvas. */
  const [report, setReport] = useState<CheckReport | null>(null);
  /** The panel sheet shown (its index) and the selected item of it. */
  const [panelIndex, setPanelIndex] = useState(0);
  const [panelSelected, setPanelSelected] = useState<PanelSelection>(null);
  /** The group of the last frame: a selection and a group are never both set. */
  const [panelGroup, setPanelGroup] = useState<PanelGroup | null>(null);
  const selectPanel = useCallback((sel: PanelSelection) => {
    setPanelSelected(sel);
    setPanelGroup(null);
  }, []);
  const onPanelGroup = useCallback((group: PanelGroup | null) => {
    setPanelGroup(group);
    setPanelSelected(null);
  }, []);
  const panel = usePanelData(panelIndex, mode === "panel", revision);
  /** The last job (upload or flash) from the backend. */
  const [job, setJob] = useState<JobEvent | null>(null);
  const [checkPopup, setCheckPopup] = useState<import("@/components/AppBar").CheckPopupState | null>(null);
  const dismissCheck = useCallback(() => setCheckPopup(null), []);
  /** A short message about a failed job. */
  const [toast, setToast] = useState<{ text: string } | null>(null);
  const [selectedPort, setSelectedPort] = useState<string>("");
  const [logEntries, setLogEntries] = useState<LogEntry[]>([]);
  const logId = useRef(1);
  const busy = job?.state === "running" || checkPopup?.state === "running";

  const appendLog = useCallback((level: LogEntry["level"], text: string, block?: string) => {
    if (!text) return;
    setLogEntries((prev) => [...prev, { id: logId.current++, level, text, block }].slice(-500));
  }, []);
  const clearLog = useCallback(() => setLogEntries([]), []);
  const [associationWarning, setAssociationWarning] = useState<"missing" | "other" | null>(null);
  const [dismissedNotices, setDismissedNotices] = useState<string[]>([]);
  useEffect(() => {
    let active = true;
    void api.projectFileAssociation().then((status) => {
      if (active && (status === "missing" || status === "other")) setAssociationWarning(status);
    }).catch(() => undefined);
  return () => { active = false; };
  }, []);

  const showInfo = useCallback(
    (text: string) => {
      setMessage({ kind: "info", text });
      appendLog("info", text);
    },
    [appendLog],
  );
  const showError = useCallback(
    (e: unknown) => {
      const text = errorText(e);
      setMessage({ kind: "error", text });
      appendLog("error", text);
    },
    [appendLog],
  );

  const changeMode = useCallback((next: Mode) => {
    if (projectSwitch.current) return;
    const id = ++modeChange.current;
    if (mode !== "web" || next === mode || debugOnRef.current) {
      setMode(next);
      return;
    }
    void flushWebDesigner().then(() => {
      if (modeChange.current === id && !projectSwitch.current) setMode(next);
    }, (err) => {
      if (modeChange.current === id) showError(err);
    });
  }, [mode, showError]);

  /** The debug link: its summary (null when never connected); its ports go to simStore like the simulation. */
  const [debugInfo, setDebugInfo] = useState<DebugInfo | null>(null);
  const debugOn = debugInfo?.connected ?? false;
  const [debugObservationMode, setDebugObservationMode] = useState<DebugObservationMode>("all");
  useEffect(() => { if (!debugOn) setDebugObservationMode("all"); }, [debugOn]);
  const debugParamsOnline = debugOn && debugInfo?.online === true;
  const [debugParamsBlock, setDebugParamsBlock] = useState<string>();
  const dialogBlock = debugOn ? (debugParamsOnline && debugParamsBlock) : propertiesBlock;
  useEffect(() => { if (!debugParamsOnline) setDebugParamsBlock(undefined); }, [debugParamsOnline]);
  useEffect(() => {
    if (debugOn) return;
    setMessage((current) =>
      current?.kind === "info" && current.text === DEBUG_LOCK_NOTICE ? null : current,
    );
    setLogEntries((entries) =>
      entries.filter((entry) => entry.level !== "info" || entry.text !== DEBUG_LOCK_NOTICE),
    );
  }, [debugOn]);
  /** The link is on, read by callbacks without re-creating them on every change. */
  const debugOnRef = useRef(false);
  /** A toolbar operation also spans confirmation, disconnect or queuing an upload. */
  const [debugConnecting, setDebugConnecting] = useState(false);
  const debugActionPending = useRef(false);
  /** The diagnostics window of the debug link: open flag and the latest figures of the board. */
  const [journalOpen, setJournalOpen] = useState(false);
  const [diagOpen, setDiagOpen] = useState(false);
  const [debugDiag, setDebugDiag] = useState<DiagInfo | null>(null);
  /** The values window: open flag and the rows of the board. */
  const [valuesOpen, setValuesOpen] = useState(false);
  const [debugValues, setDebugValues] = useState<{ values: DebugValue[]; texts: DebugText[] }>({ values: [], texts: [] });

  const lastFirmwareWarning = useRef<string | null>(null);
  const playbackRef = useRef(new DebugPlayback());
  const playbackTimerRef = useRef<number | null>(null);
  const lastPlaybackFrameRef = useRef<DebugFrame | null>(null);

  const stopPlayback = useCallback(() => {
    if (playbackTimerRef.current !== null) {
      window.clearTimeout(playbackTimerRef.current);
      playbackTimerRef.current = null;
    }
    lastPlaybackFrameRef.current = null;
  }, []);

  useEffect(() => stopPlayback, [stopPlayback]);

  const schedulePlayback = useCallback(() => {
    if (playbackTimerRef.current !== null) return;
    const tick = () => {
      playbackTimerRef.current = null;
      if (document.hidden) return;
      const now = performance.now();
      const playback = playbackRef.current;
      const rendered = playback.frameAt(now);
      if (rendered && rendered.connected && rendered !== lastPlaybackFrameRef.current) {
        lastPlaybackFrameRef.current = rendered;
        setSimFrame(debugToSimFrame(rendered));
      }
      if (playback.hasPending(now)) {
        // 100 ms (10 fps) keeps canvas blinking clear while cutting React Flow redraw CPU load.
        playbackTimerRef.current = window.setTimeout(tick, 100);
      }
    };
    playbackTimerRef.current = window.setTimeout(tick, 100);
  }, []);

  /** A debug frame: values go to the canvas store, the state changes only when the summary does. */
  const applyDebugFrame = useCallback((frame: DebugFrame) => {
    const warning = frame.connected && frame.firmware_mismatch ? firmwareWarning(frame.firmware_mismatch) : null;
    if (warning !== lastFirmwareWarning.current) {
      lastFirmwareWarning.current = warning;
      if (warning) appendLog("warning", warning);
    }
    const info: DebugInfo = {
      connected: frame.connected,
      online: frame.online,
      status: frame.status,
      needs_password: frame.needs_password,
      stale: frame.stale,
      firmware_mismatch: frame.firmware_mismatch,
      safe_mode: frame.safe_mode,
      text_debug_unavailable: frame.text_debug_unavailable,
      watch_mask: frame.watch_mask,
      forced: frame.forced,
      address: frame.address,
    };
    const now = performance.now();
    const playback = playbackRef.current;
    if (frame.connected) {
      playback.push(frame, now);
      const rendered = playback.frameAt(now) ?? frame;
      if (!document.hidden && rendered !== lastPlaybackFrameRef.current) {
        lastPlaybackFrameRef.current = rendered;
        setSimFrame(debugToSimFrame(rendered));
      }
      if (!document.hidden && playback.hasPending(now)) schedulePlayback();
      else stopPlayback();
    } else if (debugOnRef.current) {
      stopPlayback();
      playback.reset();
      setSimFrame(null);
    }
    // Once, on connect: the backend refuses schema edits until the link is closed.
    if (frame.connected && !debugOnRef.current) showInfo(DEBUG_LOCK_NOTICE);
    setDebugDiag((prev) => (JSON.stringify(prev) === JSON.stringify(frame.diag) ? prev : frame.diag));
    setDebugValues((prev) =>
      JSON.stringify(prev.values) === JSON.stringify(frame.values) && JSON.stringify(prev.texts) === JSON.stringify(frame.texts)
        ? prev
        : { values: frame.values, texts: frame.texts },
    );
    if (!frame.connected) {
      setDiagOpen(false);
      setValuesOpen(false);
    }
    debugOnRef.current = frame.connected;
    setDebugInfo((prev) => (prev && JSON.stringify(prev) === JSON.stringify(info) ? prev : info));
  }, [appendLog, schedulePlayback, showInfo, stopPlayback]);

  // Request sequence: only the newest response may set the status and the tree.
  const seq = useRef(0);

  const refreshTree = useCallback(async (id = ++seq.current) => {
    try {
      const t = await api.projectTree();
      if (id !== seq.current) return;
      setTree(t);
      setTreeError(null);
    } catch (e) {
      if (id !== seq.current) return;
      setTree(null);
      setTreeError(errorText(e));
    }
  }, []);

  /** Re-reads status and the project tree, then every view of the project. */
  const reload = useCallback(async () => {
    const id = ++seq.current;
    try {
      const st = await api.status();
      if (id === seq.current) setStatus(st);
    } catch (e) {
      showError(e);
    }
    await refreshTree(id);
    setRevision((r) => r + 1);
  }, [refreshTree, showError]);

  const disconnect = useCallback(async () => {
    await api.debugDisconnect();
    debugOnRef.current = false;
    setSimFrame(null);
    setDebugInfo(null);
  }, []);
  const { write, stop: stopDebug, dialog: changesDialog, reminder } =
    useDebugChanges(status, debugOn, disconnect, reload, showError, showInfo);

  /** The simulation mode is on; its frames live in simStore, so they do not redraw the window. */
  const [simOn, setSimOn] = useState(false);
  /** Unsubscribes from the simulation frames; set exactly while the mode is on. */
  const simUnsub = useRef<(() => void) | null>(null);

  /** Turns the simulation mode on: the backend builds it from the open project, frames follow as events. */
  const startSim = useCallback(async () => {
    try {
      // The simulation and the debug link are exclusive: the link is closed first.
      if (debugOnRef.current && !(await stopDebug())) return;
      const frame = await api.simStart();
      simUnsub.current?.();
      // Unlistening is asynchronous in Tauri: a frame that comes after «Стоп» must not turn the mode back on.
      simUnsub.current = api.onSim((next) => {
        if (simUnsub.current) setSimFrame(next);
      });
      setSimFrame(frame);
      setSimOn(true);
      showInfo(SIM_LOCK_NOTICE);
    } catch (e) {
      showError(e);
    }
  }, [showError, showInfo, stopDebug]);

  /** Turns the simulation mode off, whether or not the backend could stop it cleanly. */
  const stopSim = useCallback(async () => {
    try {
      await api.simStop();
    } catch (e) {
      showError(e);
    }
    simUnsub.current?.();
    simUnsub.current = null;
    setSimFrame(null);
    setSimOn(false);
  }, [showError]);

  const toggleSim = useCallback(() => {
    if (simUnsub.current) void stopSim();
    else void startSim();
  }, [startSim, stopSim]);

  const activateDebug = useCallback(
    async (link: string | null, force: boolean) => {
      if (busy || debugActionPending.current) return;
      debugActionPending.current = true;
      setDebugConnecting(true);
      try {
        await runDebugActivation(link, {
          force,
          connected: debugOnRef.current,
          simulating: simUnsub.current !== null,
        }, {
          confirm: (message) => window.confirm(message),
          connect: api.debugConnect,
          disconnect: async () => {
            if (debugOnRef.current) await stopDebug();
            else await disconnect();
          },
          stopSimulation: stopSim,
          upload: async (port, debug) => {
            if (debugOnRef.current && !(await stopDebug())) return;
            await api.upload(port, debug);
          },
          applyFrame: applyDebugFrame,
          showInfo,
        });
      } catch (e) {
        showError(e);
      } finally {
        debugActionPending.current = false;
        setDebugConnecting(false);
      }
    },
    [applyDebugFrame, busy, disconnect, showError, showInfo, stopDebug, stopSim],
  );

  const releaseDebug = useCallback(async () => {
    try {
      await api.debugRelease(null);
    } catch (e) {
      showError(e);
    }
  }, [showError]);

  // Debug frames arrive for as long as the window lives; they are ignored while the link is off.
  useEffect(() => api.onDebug(applyDebugFrame), [applyDebugFrame]);

  /** A hand-set value: forced on the board while the debug link is on, else set in the simulation. */
  const simSet = useCallback(
    async (port: string, value: boolean | number | string | null) => {
      try {
        if (debugOnRef.current) {
          if (value === null) await api.debugRelease(port);
          else await api.debugSet(port, value);
        } else await api.simSet(port, value);
      } catch (e) {
        showError(e);
      }
    },
    [showError],
  );

  // Turned off when the component goes away.
  useEffect(() => () => simUnsub.current?.(), []);

  // The schematic changed while the simulation runs: the backend rebuilds it, hand-set values stay.
  useEffect(() => {
    if (!simUnsub.current) return;
    api.simSync().catch(showError);
  }, [revision, showError]);

  const focusOn = useCallback((target: FocusTarget) => {
    focusCount.current += 1;
    setFocus({ target, nonce: focusCount.current });
  }, []);

  const openProperties = useCallback((id: string) => setPropertiesBlock(id), []);

  const onFocusMissed = useCallback(() => showInfo("Не стоит на листе"), [showInfo]);

  /** A panel edit is done: the selection it names is shown, and every view is read again. */
  const onPanelEdited = useCallback(
    (next?: PanelSelection) => {
      if (next !== undefined) {
        setPanelSelected(next);
        setPanelGroup(null);
      }
      void reload();
    },
    [reload],
  );

  /** A failed panel edit goes to a toast, as a failed job does. */
  const onPanelError = useCallback((e: unknown) => setToast({ text: errorText(e) }), []);

  const closeToast = useCallback(() => setToast(null), []);
  const closeReport = useCallback(() => setReport(null), []);

  /** F7 summary lives under the check button; all diagnostic rows remain in Messages. */
  const check = useCallback(async () => {
    setReport(null);
    setMessage(null);
    setCheckPopup({ state: "running" });
    try {
      const result = await api.checkProject();
      const next = reportFromCheck(result);
      setCheckPopup({ state: next.errors.length ? "error" : "ok", report: next });
      appendLog(next.errors.length ? "error" : next.warnings.length ? "warning" : "ok", reportSummary(next));
      for (const item of next.errors) appendLog("error", item.text, item.block ?? undefined);
      for (const item of next.warnings) appendLog("warning", item.text, item.block ?? undefined);
    } catch (e) {
      const text = errorText(e);
      setCheckPopup({ state: "error", text });
      appendLog("error", text);
    }
  }, [appendLog]);

  /** Build of the modules: a failure goes to the panel as an error row. */
  const build = useCallback(async () => {
    try {
      const result = await api.buildModules();
      setReport(null);
      showInfo(`Собрано модулей: ${result.modules.length}`);
    } catch (e) {
      const text = errorText(e);
      setReport(reportFromBuildError(text));
      showError(text);
    }
  }, [showError, showInfo]);

  const upload = useCallback(
    async (port: string | null, forceMaster = false) => {
      try {
        if (forceMaster || port === null) {
          const settings = port === null ? await api.projectSettings() : null;
          const target = port ?? settings?.host ?? settings?.port;
          if (forceMaster) {
            if (!window.confirm(`Принудительно обновить ядро и залить проект${target ? ` на ${target}` : ""}?`)) return;
          } else if (target && !window.confirm(`Залить проект на ${target}?`)) return;
        }
        let prepareOta = false;
        // A USB layout migration requires explicit local approval, not a
        // network fallback. Standard F5 remains available if declined.
        if (port && /^COM\d+$/i.test(port)) {
          const settings = await api.projectSettings();
          if (settings.fqbn.toLowerCase().includes("c6") && await api.otaPreparationAvailable(settings.host)) {
            prepareOta = window.confirm("Подготовить ESP32-C6 к обновлению ядра по Wi-Fi? Будет сделан полный бэкап flash, проверена новая разметка и перенесены модули. Для защищённого соединения используется время компьютера. Отмена — обычная USB-заливка.");
          }
        }
        if (debugOnRef.current && !(await stopDebug())) return;
        await api.upload(port, false, forceMaster, prepareOta);
      } catch (e) {
        showError(e);
      }
    },
    [showError, stopDebug],
  );

  const manualFlash = useCallback(
    async (port: string | null) => {
      if (!window.confirm("Ручная прошивка ядра по USB может изменить загрузочные разделы. Продолжить?")) return;
      try {
        if (debugOnRef.current && !(await stopDebug())) return;
        await api.flashMaster(port);
      } catch (e) {
        showError(e);
      }
    },
    [showError, stopDebug],
  );

  // Job events: the status bar follows every job; a failed one also shows a toast.
  useEffect(
    () =>
      api.onJob((ev) => {
        setJob(ev);
        if (ev.state === "ok") appendLog("ok", ev.text);
        if (ev.state === "error") appendLog("error", ev.text);
      }),
    [appendLog],
  );

  // The web pages changed the project: re-read the views.
  useEffect(
    () =>
      api.onProjectChanged(() => {
        void reload();
      }),
    [reload],
  );

  // Loads the initial state once on start.
  useEffect(() => {
    api.status().then(setStatus).catch(showError);
    void refreshTree();
  }, [refreshTree, showError]);

  /** Runs a backend action, stores the new status and reports the result. */
  const runAction = useCallback(
    async (label: string, action: () => Promise<Status>, reloadTree: boolean, rethrow = false) => {
      const id = ++seq.current;
      try {
        const next = await action();
        if (id !== seq.current) return;
        setStatus(next);
        if (reloadTree) await refreshTree(id);
        setRevision((r) => r + 1);
        showInfo(label);
      } catch (e) {
        if (rethrow) throw e;
        showError(e);
      }
    },
    [refreshTree, showError, showInfo],
  );

  /** After saving the old web view, retire its document before touching the backend project.
   * Ordinary edits change revision, not projectGeneration, and never remount the constructor. */
  const replaceProject = useCallback(
    async (label: string, action: () => Promise<Status>, dirtyQuestion?: string) => {
      if (projectSwitch.current) return false;
      projectSwitch.current = true;
      let covered = false;
      try {
        if (modeRef.current === "web") await flushWebDesigner();
        // A previously pending iframe edit can have made the project dirty just now.
        if (dirtyQuestion && (await api.status()).dirty && !window.confirm(dirtyQuestion)) return false;
        ++modeChange.current;
        setOpenDialogVisible(false);
        setPropertiesBlock(null);
        setReport(null);
        covered = true;
        flushSync(() => setReplacingProject(true));
        if (simUnsub.current) await stopSim();
        await runAction(label, async () => {
          const next = await action();
          nextProjectGeneration();
          return next;
        }, true, true);
        return true;
      } catch (e) {
        showError(e);
        return false;
      } finally {
        if (covered) setReplacingProject(false);
        projectSwitch.current = false;
      }
    },
    [runAction, showError, stopSim],
  );

  const openProject = useCallback(
    async (path: string, confirmed = false, label = "Проект открыт") => {
      await replaceProject(label, () => api.openProject(path), confirmed
        ? undefined : "Есть несохранённые изменения. Открыть другой проект?");
    },
    [replaceProject],
  );

  /** Asks for the project password; resolves with the typed password, or null when cancelled. */
  const askPassword = useCallback(
    (error: string) =>
      new Promise<string | null>((resolve) => {
        passwordReply.current = resolve;
        setPasswordAsk({ error });
      }),
    [],
  );

  const answerPassword = (password: string | null) => {
    passwordReply.current?.(password);
    passwordReply.current = null;
    setPasswordAsk(null);
  };

  /** «Выгрузить из контроллера»: the board copy goes to a file the user picks, then it is opened as a project. */
  const pull = useCallback(
    async (port: string | null) => {
      let output: string | null;
      try {
        output = await api.pickSaveProjectFile();
      } catch (e) {
        showError(e);
        return;
      }
      if (!output) return;
      showInfo("Читаю проект с платы…");
      let password: string | null = null;
      for (;;) {
        try {
          await api.pullProject(port, password, output);
          break;
        } catch (e) {
          const again = needsPassword(e) || (password !== null && isWrongPassword(e));
          if (!again) {
            showError(e);
            return;
          }
          const typed = await askPassword(password !== null ? errorText(e) : "");
          if (typed === null) {
            showInfo("Выгрузка отменена");
            return;
          }
          password = typed;
        }
      }
      // Unsaved changes of the open project are asked about before it is replaced.
      if (status?.dirty) {
        if (!window.confirm("Есть несохранённые изменения. Открыть выгруженный проект?")) {
          showInfo("Проект выгружен: " + output);
          return;
        }
        await openProject(output, true);
      } else {
        await openProject(output);
      }
    },
    [askPassword, openProject, showError, showInfo, status?.dirty],
  );

  /** Double click in the library: the block goes onto the current sheet, placed by the backend. */
  const addBlock = useCallback(
    async (type: string) => {
      try {
        await api.runCommand("add_block", { type, sheet });
        await reload();
      } catch (e) {
        showError(e);
      }
    },
    [sheet, reload, showError],
  );

  /** «Открыть»: the system file dialog in the app; file picker in browser demo; path dialog in mocks. */
  const requestOpen = useCallback(async () => {
    if (demoMode) {
      demoFileInput.current?.click();
      return;
    }
    if (!api.isTauri()) {
      setOpenDialogVisible(true);
      return;
    }
    try {
      const path = await api.pickProjectFile();
      if (path) await openProject(path);
    } catch (e) {
      showError(e);
    }
  }, [demoMode, openProject, showError]);

  /** Loads a built-in example into the current browser demo session. */
  const openDemoExample = useCallback(
    async (id: string) => {
      if (await replaceProject(`Пример «${id}» открыт`, () => api.openDemoExample(id),
        "Есть несохранённые изменения. Открыть выбранный пример?")) setSheet(1);
    },
    [replaceProject],
  );

  /** Uploads a local `.crab` file into the current browser demo session. */
  const onDemoFilePicked = useCallback(
    async (e: React.ChangeEvent<HTMLInputElement>) => {
      const file = e.target.files?.[0];
      e.target.value = "";
      if (!file) return;
      if (await replaceProject(`Файл «${file.name}» загружен`, () => api.uploadDemoProject(file),
        "Есть несохранённые изменения. Загрузить выбранный файл?")) setSheet(1);
    },
    [replaceProject],
  );

  const openExampleHere = useCallback(async (id: string) => {
    if (await replaceProject("Пример открыт отдельной копией", () => api.openExampleCopy(id),
      "Есть несохранённые изменения. Открыть выбранный пример?")) setSheet(1);
  }, [replaceProject]);

  const requestExample = useCallback((id: string) => {
    if (demoMode) { void openDemoExample(id); return; }
    if (!api.isTauri()) { void openDemoExample(id); return; }
    if (status?.name) void api.openNewWindow(id).catch(showError);
    else void openExampleHere(id);
  }, [demoMode, openDemoExample, openExampleHere, showError, status?.name]);

  /** Opens the «Новый проект» dialog; unsaved changes are asked about first, as for opening. */
  const requestNewProject = useCallback((example?: string) => {
    // With a project open the desktop editor leaves it be and works in another window.
    if (!demoMode && api.isTauri() && status?.name) {
      void api.openNewWindow(example ?? null).catch(showError);
      return;
    }
    if (status?.dirty && !window.confirm("Есть несохранённые изменения. Создать новый проект?")) {
      return;
    }
    setNewProjectExample(example ?? null);
    setNewProjectVisible(true);
  }, [demoMode, showError, status?.dirty, status?.name]);

  const handledStartupRequest = useRef(false);
  useEffect(() => {
    if (!api.isTauri()) return;
    let active = true;
    void api
      .newRequest()
      .then((asked) => {
        if (!active || !asked || handledStartupRequest.current) return;
        handledStartupRequest.current = true;
        if (asked.example) { void openExampleHere(asked.example); return; }
        setNewProjectExample(null);
        setNewProjectVisible(true);
      })
      .catch(showError);
  return () => { active = false; };
  }, [openExampleHere, showError]);

  /** The new project is open: the status, tree and canvas are read again. */
  const onProjectCreated = useCallback(
    (next: Status) => {
      setNewProjectVisible(false);
      setPropertiesBlock(null);
      setReport(null);
      if (simUnsub.current) void stopSim();
      nextProjectGeneration();
      showInfo(`Проект «${next.name ?? ""}» открыт`);
      void reload();
    },
    [reload, showInfo, stopSim],
  );

  const save = useCallback(async () => {
    if (demoMode) {
      api.downloadDemoProject();
      showInfo("Файл проекта .crab скачивается");
      return;
    }
    try {
      await runAction("Сохранено", () => api.saveProject(), false, true);
    } catch (e) {
      if (!String(e instanceof Error ? e.message : e).startsWith(api.CHANGED_ON_DISK)) return showError(e);
      // Another program (e.g. the AI over MCP) rewrote the file. window.confirm has two buttons only, so two questions.
      if (window.confirm("Файл проекта изменён другой программой (например, ИИ через MCP).\nПерезаписать его вашей версией?\n(«Отмена» — предложит перечитать с диска.)")) {
        await runAction("Сохранено", () => api.saveProject(true), false);
      } else if (status?.path && window.confirm("Перечитать с диска? Ваши несохранённые правки пропадут.")) {
        await openProject(status.path, true, "Проект перечитан");
      }
    }
  }, [demoMode, openProject, runAction, showError, showInfo, status?.path]);
  /** «Сохранить как…»: the file the user picks becomes the project file; an existing file is asked about first. */
  const saveAs = useCallback(async () => {
    if (demoMode || !api.isTauri() || !status?.name) return;
    const stem = status.path?.split(/[\/]/).pop()?.replace(/\.crab$/i, "") ?? status.name;
    let target: string | null;
    try {
      target = await api.pickSaveProjectFile("Сохранить проект как", `${stem}.crab`);
    } catch (e) {
      showError(e);
      return;
    }
    if (!target) return;
    const file = target;
    try {
      await runAction("Сохранено", () => api.saveProjectAs(file), false, true);
    } catch (e) {
      if (!errorText(e).startsWith(api.ALREADY_EXISTS)) return showError(e);
      if (!window.confirm("Файл с таким именем уже есть. Перезаписать его?")) return;
      try {
        await runAction("Сохранено", () => api.saveProjectAs(file, true), false, true);
      } catch (e2) {
        showError(e2);
      }
    }
  }, [demoMode, runAction, showError, status?.name, status?.path]);
  // Autosave only refreshes the status: no revision bump, no toast.
  const autosave = useCallback(() => {
    const id = ++seq.current;
    api
      .saveProject()
      .then((next) => {
        if (id === seq.current) setStatus(next);
      })
      .catch(showError);
  }, [showError]);
  const undo = useCallback(() => runAction("Отменено", () => api.undo(), true), [runAction]);
  const redo = useCallback(() => runAction("Повторено", () => api.redo(), true), [runAction]);

  useEffect(() => {
    let alive = true;
    api
      .editorSettings()
      .then((s) => {
        if (alive) setAutosaveMinutes(s.autosave_minutes);
      })
      .catch(showError);
  return () => {
      alive = false;
    };
  }, [showError]);

  // Closing the window with unsaved changes asks first.
  const dirtyRef = useRef(false);
  dirtyRef.current = status?.dirty ?? false;
  useEffect(() => {
    if (demoMode || !api.isTauri()) return;
    const un = getCurrentWindow().onCloseRequested((e) => {
      if (dirtyRef.current && !window.confirm("Есть несохранённые изменения. Закрыть без сохранения?")) {
        e.preventDefault();
      }
    });
  return () => void un.then((f) => f());
  }, [demoMode]);

  useEffect(() => {
    if (demoMode || autosaveMinutes <= 0 || !status?.dirty || status?.path == null) return;
    const id = window.setInterval(() => {
      autosave();
    }, autosaveMinutes * 60_000);
  return () => window.clearInterval(id);
  }, [demoMode, autosaveMinutes, status?.dirty, status?.path, autosave]);

  // Keyboard shortcuts: Ctrl+S save, Ctrl+Shift+S save as, Ctrl+Z undo, Ctrl+Y / Ctrl+Shift+Z redo, Ctrl+O open.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (document.querySelector("dialog[open]")) return;
      const action = matchAppShortcut(e);
      if (!action) return;
      if (action === "journal") {
        if (!demoMode && api.isTauri()) {
          e.preventDefault();
          if (!e.repeat) setJournalOpen((open) => !open);
        }
        return;
      }
      e.preventDefault();
      if (debugOnRef.current && action !== "pinLeft" && action !== "pinRight") return;
      switch (action) {
        case "check":
          void check();
          break;
        case "upload":
          if (!demoMode && !busy && status?.name != null) void upload(null);
          break;
        case "forceMaster":
          if (!demoMode && !busy && status?.name != null) void upload(null, true);
          break;
        case "fullscreen":
          void api.toggleFullscreen();
          break;
        case "save":
          void save();
          break;
        case "saveAs":
          void saveAs();
          break;
        case "new":
          requestNewProject();
          break;
        case "open":
          void requestOpen();
          break;
        case "pinLeft":
          setLeftPinned(!leftPinned);
          break;
        case "pinRight":
          setRightPinned(!rightPinned);
          break;
        case "undo":
          void undo();
          break;
        case "redo":
          void redo();
          break;
      }
    };
    window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
  }, [demoMode, save, saveAs, undo, redo, check, upload, busy, status?.name, requestNewProject, requestOpen, leftPinned, rightPinned, setLeftPinned, setRightPinned]);

  const appNotices: AppNotice[] = [];
  const dismissNotice = (id: string) =>
    setDismissedNotices((prev) => (prev.includes(id) ? prev : [...prev, id]));
  if (associationWarning && !dismissedNotices.includes("association")) {
    appNotices.push({
      id: "association",
      text:
        associationWarning === "missing"
          ? "Windows не нашла программу для открытия файлов .crab."
          : "Файлы .crab открываются другой программой или другой копией CrabLogic.",
      action: {
        label: "Настройки",
        onClick: () => {
          setAssociationWarning(null);
          setSettingsTab("editor");
        },
      },
      onDismiss: () => setAssociationWarning(null),
    });
  }
  if (debugInfo?.connected) {
    if (debugInfo.firmware_mismatch && !dismissedNotices.includes("firmware-mismatch")) {
      appNotices.push({
        id: "firmware-mismatch",
        text: firmwareWarning(debugInfo.firmware_mismatch),
        onDismiss: () => dismissNotice("firmware-mismatch"),
      });
    }
    if (debugInfo.safe_mode && !dismissedNotices.includes("safe-mode")) {
      appNotices.push({
        id: "safe-mode",
        text: safeModeWarning(debugInfo.safe_mode),
        onDismiss: () => dismissNotice("safe-mode"),
      });
    }
    if (debugInfo.text_debug_unavailable && !dismissedNotices.includes("text-debug-unavailable")) {
      appNotices.push({
        id: "text-debug-unavailable",
        text: "Прошивка на плате не передаёт текстовые значения в отладку.",
        onDismiss: () => dismissNotice("text-debug-unavailable"),
      });
    }
  }

  return (
    <div className="flex h-full flex-col">
      {demoMode && (
        <input
          ref={demoFileInput}
          type="file"
          accept=".crab"
          className="hidden"
          onChange={(e) => void onDemoFilePicked(e)}
        />
      )}
      <AppBar
        demoMode={demoMode}
        status={status}
        boardName={tree?.board_name ?? null}
        port={selectedPort}
        onPortChange={setSelectedPort}
        valuesOpen={valuesOpen}
        onToggleValues={() => setValuesOpen((v) => !v)}
        diagOpen={diagOpen}
        onToggleDiag={() => setDiagOpen((v) => !v)}
        theme={theme}
        onNew={requestNewProject}
        onOpen={requestOpen}
        onOpenExample={requestExample}
        onSave={save}
        onSaveAs={!demoMode && api.isTauri() ? () => void saveAs() : undefined}
        onUndo={undo}
        onRedo={redo}
        onOpenSettings={(tab) => setSettingsTab(tab)}
        onToggleFullscreen={() => void api.toggleFullscreen()}
        onOpenWeb={() => changeMode("web")}
        onOpenHelp={setHelpPage}
        busy={busy}
        onCheck={check}
        onBuild={build}
        onUpload={upload}
        onManualFlash={manualFlash}
        job={job}
        checkPopup={checkPopup}
        onDismissCheck={dismissCheck}
        onPull={pull}
        simOn={simOn}
        onToggleSim={toggleSim}
        debugOn={debugOn}
        debugConnecting={debugConnecting}
        debugObservationMode={debugObservationMode}
        debugObservationAvailable={debugInfo?.watch_mask === true && debugInfo.online}
        onDebugObservationMode={setDebugObservationMode}
        debugStatus={debugInfo?.status ?? ""}
        debugForced={debugInfo?.forced ?? 0}
        onToggleDebug={activateDebug}
        onReleaseDebug={releaseDebug}
        notices={appNotices}
      />

      {changesDialog}
      {reminder}
      <div className="flex min-h-0 flex-1">
        <DebugReadPanel active={debugOn}>
        <ProjectPanel
          sections={sidebarSections}
          rail={
            <NavRail
              mode={mode}
              onModeChange={changeMode}
              webEnabled={Boolean(tree?.network.services.some((s) => s.kind === "web_ui" && s.on))}
            />
          }
          revision={revision}
          tree={tree}
          mode={mode}
          error={treeError}
          sheet={sheet}
          onFocus={focusOn}
          onOpenProperties={openProperties}
          onReload={reload}
          onNotice={showInfo}
          onError={showError}
          panelSelection={panelSelected}
          onPanelEdited={onPanelEdited}
          panelInfo={panel.info}
          pinned={leftPinned}
          onPinnedChange={setLeftPinned}
        />
        </DebugReadPanel>
        <CentreArea
          mode={debugOn ? "logic" : mode}
          projectGeneration={projectGeneration}
          replacingProject={replacingProject}
          debugFocus={debugOn}
          debugObservationMode={debugObservationMode}
          debugObservationAvailable={debugInfo?.watch_mask === true && debugInfo.online}
          onDebugObservationMode={setDebugObservationMode}
          onOpenDebugParams={debugParamsOnline ? setDebugParamsBlock : undefined}
          revision={revision}
          onReload={reload}
          onOpenProperties={debugOn ? () => undefined : openProperties}
          sheet={sheet}
          onSheetChange={setSheet}
          focus={focus}
          onFocusMissed={onFocusMissed}
          report={report}
          onFocusBlock={(id) => focusOn({ kind: "block", id })}
          onCloseReport={closeReport}
          panel={panel}
          panelIndex={panelIndex}
          onPanelIndexChange={(next) => {
            setPanelIndex(next);
            setPanelSelected(null);
            setPanelGroup(null);
          }}
          panelSelected={panelSelected}
          onPanelSelect={selectPanel}
          panelGroup={panelGroup}
          onPanelGroup={onPanelGroup}
          onPanelEdited={onPanelEdited}
          onPanelError={onPanelError}
          onPanelNotice={showInfo}
          simOn={simOn}
          onSimSet={simSet}
          onOpenPage={(page, widget) => {
            if (debugOn) return;
            wantWidget(widget ?? null);
            changeMode(page);
          }}
          dark={theme.dark}
          defaultZoom={logicZoom}
        />
        <DebugReadPanel active={debugOn}>
          <SidebarSectionScope store={sidebarSections} side="right" mode={mode}>
            <SidePanel
              mode={mode}
              revision={revision}
              panelInfo={panel.info}
              panelSelection={panelSelected}
              onPanelEdited={onPanelEdited}
              onError={showError}
              onAddBlock={addBlock}
              pinned={rightPinned}
              onPinnedChange={setRightPinned}
            />
          </SidebarSectionScope>
        </DebugReadPanel>
      </div>

      <BottomPanel
        log={logEntries}
        onFocusBlock={(id) => focusOn({ kind: "block", id })}
        onClearLog={clearLog}
        selectedPort={selectedPort === "" ? null : selectedPort}
        busy={busy}
        debugOn={debugOn}
      />

      {debugOn && valuesOpen && (
        <ValuesWindow
          values={debugValues.values.map((v) => ({ ...v, can_set: false }))}
          texts={debugValues.texts}
          online={debugInfo?.online ?? false}
          onClose={() => setValuesOpen(false)}
          onError={showError}
        />
      )}

      <DebugReadPanel active={debugOn} dim={false}>
      {journalOpen && <DiagnosticJournal editorMessages={logEntries} onClose={() => setJournalOpen(false)} />}
      {debugOn && diagOpen && (
        <DiagnosticsWindow diag={debugDiag} onClose={() => setDiagOpen(false)} onError={showError} />
      )}

      </DebugReadPanel>
      <StatusBar status={status} message={message} boardAddress={debugInfo?.address ?? null} onBoardAddress={(ip) => api.openBoardPage(ip).catch(showError)} />

      {toast && <Toast text={toast.text} onClose={closeToast} />}

      {dialogBlock && (
        <BlockDialog
          key={debugOn ? "live:" + dialogBlock : "edit"}
          debug={debugOn}
          write={write}
          blockId={dialogBlock}
          revision={revision}
          onEdited={reload}
          onError={showError}
          onClose={() => debugOn ? setDebugParamsBlock(undefined) : setPropertiesBlock(null)}
          onRenamed={setPropertiesBlock}
        />
      )}

      {!debugOn && openDialogVisible && <OpenDialog onClose={() => setOpenDialogVisible(false)} onOpen={openProject} />}

      {passwordAsk && (
        <PasswordDialog
          title="Пароль проекта на плате"
          hint="Проект на плате защищён паролем. Введите пароль, чтобы выгрузить его."
          error={passwordAsk.error || undefined}
          onSubmit={answerPassword}
          onCancel={() => answerPassword(null)}
        />
      )}

      {!debugOn && newProjectVisible && (
        <NewProjectDialog
          onClose={() => setNewProjectVisible(false)}
          onCreated={onProjectCreated}
          initialExample={newProjectExample ?? undefined}
        />
      )}
      {!debugOn && helpPage !== null && <HelpDialog page={helpPage} onClose={() => setHelpPage(null)} />}
      {!debugOn && <TelemetryConsentDialog />}
      <DebugMuted active={debugOn}><UpdateNotice /></DebugMuted>

      {!debugOn && settingsTab && (
        <SettingsDialog
          theme={theme}
          logicZoom={logicZoom}
          onLogicZoomChange={changeLogicZoom}
          hasProject={status?.name != null}
          initialTab={settingsTab}
          onClose={() => setSettingsTab(null)}
          onEditorSettingsChanged={(s) => setAutosaveMinutes(s.autosave_minutes)}
          onProjectSaved={(nextStatus) => {
            setStatus(nextStatus);
            void reload();
          }}
          onNotice={showInfo}
        />
      )}

      {!debugOn && boardEditorId !== undefined && (
        <BoardEditorDialog
          boardId={boardEditorId}
          onClose={() => setBoardEditorId(undefined)}
          onSaved={(savedId) => {
            showInfo(`Плата «${savedId}» сохранена`);
            void reload();
          }}
          onDeleted={(deletedId) => {
            showInfo(`Плата «${deletedId}» удалена`);
            void reload();
          }}
        />
      )}
    </div>
  );
}
