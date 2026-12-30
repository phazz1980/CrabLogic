import { observationPorts, ObservedBlocksContext, type DebugObservationMode } from "@/logic/debugObservation";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type Dispatch,
  type DragEvent,
  type MouseEvent as ReactMouseEvent,
  type SetStateAction,
} from "react";
import {
  Background,
  ControlButton,
  Controls,
  ReactFlow,
  ReactFlowProvider,
  SelectionMode,
  useEdgesState,
  useNodesState,
  useReactFlow,
  useViewport,
  type Connection,
  type Edge,
  type IsValidConnection,
  type OnDelete,
  type OnNodeDrag,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import * as api from "@crab/shared/api";
import { invoke } from "@tauri-apps/api/core";
import type { LogicView, SheetEdit, SimAction, SimFrame, ViewBlock, ViewPort } from "@crab/shared/api";
import { ContextMenu, type MenuItem } from "@/components/ContextMenu";
import { isTextInput } from "@/shortcuts";
import { BlockNode, type BlockFlowNode } from "@/logic/BlockNode";
import { blockMenu, linkMenu, portMenu, type CanvasMenuEntry } from "@crab/shared/logic/canvasMenu";
import { ConstDialog } from "@/logic/ConstDialog";
import { PortMenuContext, type PortMenuFn } from "@/logic/portMenuContext";
import { SimSetContext, type SimSetFn } from "@/logic/simContext";
import { handlePort, inHandle, LIBRARY_DRAG_TYPE, linkColor, outHandle, snapToGrid } from "@crab/shared/logic/ports";
import { LinkSheetDialog } from "@/logic/LinkSheetDialog";
import { SheetDialog, type SheetDialogValues } from "@/logic/SheetDialog";
import {
  crossSheetRefs,
  GoToBlockContext,
  OpenPageContext,
  refInput,
  SheetRefMenuContext,
  type SheetRef,
} from "@/logic/sheetRefs";
import { neighbour, nextSheet, sheetHasContent, sheetNumbers, swapExtra } from "@crab/shared/logic/sheets";
import { SHEET_TAB_ATTR, SheetTabs } from "@/logic/SheetTabs";
import { SimBar } from "@/logic/SimBar";
import { wireRouteTiming } from "@/logic/wirePulse";
import { SimEdge, WireBendContext } from "@/logic/SimEdge";
import { groupSimPorts, sameSimPorts } from "@crab/shared/logic/simFormat";
import { linkedTextInputs } from "@/logic/liveText";
import { simFrame, useSimFrame } from "@/logic/simStore";
import { FlowPulses, PulseProvider } from "./WirePulses";
import { findFocusBlock, STRUCT_DRAG_TYPE, TAG_DRAG_TYPE, UART_DRAG_TYPE, VAR_DRAG_TYPE, type FocusRequest } from "@crab/shared/logic/tags";
import {
  DEFAULT_LOGIC_ZOOM,
  logicZoomFactor,
  logicZoomLabel,
  sheetBlocksCenter,
  type LogicZoomChoice,
} from "@/logic/defaultZoom";

const EMPTY_OBSERVED: ReadonlySet<string> = new Set();
const nodeTypes = { block: BlockNode };
/** Links are smooth steps whose width follows the simulation value of their source (SimEdge). */
const edgeTypes = { sim: SimEdge };

/** How long a dragged link is held over a tab before its sheet opens. */
const TAB_HOLD_MS = 500;

/** Drag types the canvas accepts: a library block, a tag or a variable of the tree. */
const DROP_TYPES = [LIBRARY_DRAG_TYPE, TAG_DRAG_TYPE, VAR_DRAG_TYPE, STRUCT_DRAG_TYPE, UART_DRAG_TYPE];

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

export interface LogicCanvasProps {
  /** Changes after every edit or project change; the canvas reloads the logic then. */
  revision: number;
  /** Reloads status and tree after an edit; the App bumps the revision. */
  onReload: () => Promise<void>;
  /** Double click on a block: open its settings window. */
  onOpenProperties: (blockId: string) => void;
  /** The sheet shown; the App keeps it, so the tree knows the current sheet. */
  sheet: number;
  onSheetChange: (sheet: number) => void;
  /** A request from the tree to find a block: shown on its sheet, selected and centred. */
  focus: FocusRequest | null;
  /** The request names nothing on any sheet. */
  onFocusMissed: () => void;
  /** The simulation mode is on; its frames come from simStore. */
  simOn: boolean;
  debugOn: boolean;
  debugObservationMode?: DebugObservationMode;
  debugObservationAvailable?: boolean;
  onDebugObservationMode?: (mode: DebugObservationMode) => void;
  onOpenDebugParams?: (blockId: string) => void;
  /** Sets a hand-set output of the simulation (errors are shown by the App). */
  onSimSet: SimSetFn;
  /** A mark of a link to a page widget was clicked: open that view. */
  onOpenPage?: (page: "web" | "screens", widget?: string) => void;
  /** Active colour mode from the app theme state. */
  dark: boolean;
  /** Default zoom applied on startup, sheet switch, and the Fit View control. */
  defaultZoom?: LogicZoomChoice;
}

/** Index of a block by id, for the view of the current sheet. */
function VisibleOutputs({ view, sheet, pane }: { view: LogicView; sheet: number; pane: { current: HTMLDivElement | null } }) {
  const { x, y, zoom } = useViewport();
  useEffect(() => {
    const element = pane.current;
    if (!element) return;
    let timer = 0;
    let stopped = false;
    const send = () => {
      const { clientWidth: width, clientHeight: height } = element;
      const ports = document.hidden ? [] : view.blocks.flatMap(b => {
        if (b.sheet !== sheet || x + b.x * zoom > width || x + (b.x + b.w) * zoom < 0 ||
            y + b.y * zoom > height || y + (b.y + b.h) * zoom < 0) return [];
        return b.outputs.filter(p => p.ty !== "string").map(p => `${b.id}.${p.name}`);
      });
      void invoke("visible_outputs", { ports }).catch(() => {
        if (!stopped) timer = window.setTimeout(send, 500);
      });
    };
    const schedule = () => {
      clearTimeout(timer);
      timer = window.setTimeout(send, 80);
    };
    schedule();
    const observer = new ResizeObserver(schedule);
    observer.observe(element);
    document.addEventListener("visibilitychange", schedule);
    return () => {
      stopped = true;
      observer.disconnect();
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", schedule);
    };
  }, [view, sheet, x, y, zoom, pane]);
  useEffect(() => () => {
    void invoke("visible_outputs", { ports: [] }).catch(() => {});
  }, []);
  return null;
}

function blocksById(view: LogicView): Map<string, ViewBlock> {
  return new Map(view.blocks.map((b) => [b.id, b]));
}

function buildNodes(view: LogicView, sheet: number, selected: Set<string>): BlockFlowNode[] {
  const refs = crossSheetRefs(view);
  return view.blocks
    .filter((b) => b.sheet === sheet)
    .map((b) => ({
      id: b.id,
      type: "block",
      position: { x: b.x, y: b.y },
      width: b.w,
      height: b.h,
      data: { block: b, refs: refs.get(b.id) },
      selected: selected.has(b.id),
    }));
}

function buildEdges(view: LogicView, sheet: number, selected: Set<string>): Edge[] {
  const onSheet = new Set(view.blocks.filter((b) => b.sheet === sheet).map((b) => b.id));
  const edges: Edge[] = [];
  // A signal with a hand-set segment keeps the plain paths: its routed branches hang on one trunk.
  const byHand = new Set(view.links.filter((l) => l.bend != null || l.bend_y != null).map((l) => l.from));
  const pulseOffsets = new Map<string, { offset: number; speed: number }>();
  const laid = new Map(
    (view.routes ?? [])
      .filter((r) => r.sheet === sheet && !byHand.has(r.from))
      .flatMap((r) => {
        const timing = wireRouteTiming(r.branches);
        return r.branches.map((b, i) => {
          pulseOffsets.set(b.to, { offset: timing.offsets.get(b.to) ?? 0, speed: timing.speed });
          return [b.to, { points: b.points, fromSource: i === 0 }] as const;
        });
      }),
  );
  for (const link of view.links) {
    const [fromBlock, fromPort] = splitRef(link.from);
    const [toBlock, toPort] = splitRef(link.to);
    if (!onSheet.has(fromBlock) || !onSheet.has(toBlock)) continue;
    edges.push({
      // The target port is unique: one link per input.
      id: link.to,
      source: fromBlock,
      sourceHandle: outHandle(fromPort),
      target: toBlock,
      targetHandle: inHandle(toPort),
      type: "sim",
      data: {
        source: link.from,
        bend: link.bend,
        bendY: link.bend_y,
        laid: laid.get(link.to),
        pulseOffset: pulseOffsets.get(link.to)?.offset,
        pulseSpeed: pulseOffsets.get(link.to)?.speed,
      },
      selected: selected.has(link.to),
      style: { stroke: linkColor(link.ty), strokeWidth: 1.5 },
    } as Edge);
  }
  return edges;
}

function splitRef(ref: string): [string, string] {
  const dot = ref.indexOf(".");
  return dot < 0 ? [ref, ""] : [ref.slice(0, dot), ref.slice(dot + 1)];
}

/**
 * The simulation values on the nodes: only nodes whose values changed get new objects, so React
 * Flow redraws just them (it redraws by identity); the same array comes back when nothing changed.
 */
function withSimNodes(prev: BlockFlowNode[], frame: SimFrame | null, links?: LogicView["links"]): BlockFlowNode[] {
  const byBlock = frame ? groupSimPorts(frame.ports) : null;
  const byInput = frame && links ? linkedTextInputs(links, frame.ports) : null;
  let changed = false;
  const next = prev.map((n) => {
    const ports = byBlock ? (byBlock.get(n.id) ?? {}) : undefined;
    const simInputs = byInput?.get(n.id);
    if (sameSimPorts(n.data.sim, ports) && sameSimPorts(n.data.simInputs, simInputs)) return n;
    changed = true;
    return { ...n, data: { ...n.data, sim: ports, simInputs } };
  });
  return changed ? next : prev;
}

/**
 * Follows the simulation frames: a component of its own, subscribed to the frame store, so a
 * frame redraws only what changed and not the whole canvas (ten frames a second made it stutter).
 */
function SimValues({ setNodes, links }: { setNodes: Dispatch<SetStateAction<BlockFlowNode[]>>; links?: LogicView["links"] }) {
  const sim = useSimFrame();
  // Only the nodes: links read their values themselves (SimEdge).
  useEffect(() => {
    setNodes((prev) => withSimNodes(prev, sim, links));
  }, [sim, links, setNodes]);
  return null;
}

/** The simulation bar with the latest frame. */
function LiveSimBar(props: Omit<ComponentProps<typeof SimBar>, "frame">) {
  const frame = useSimFrame();
  return frame ? <SimBar frame={frame} {...props} /> : null;
}

function CanvasInner({
  revision,
  onReload,
  onOpenProperties,
  sheet: sheetProp,
  onSheetChange,
  focus,
  onFocusMissed,
  simOn,
  debugOn,
  debugObservationMode = "all",
  debugObservationAvailable = false,
  onDebugObservationMode,
  onOpenDebugParams,
  onSimSet,
  onOpenPage,
  dark,
  defaultZoom = DEFAULT_LOGIC_ZOOM,
}: LogicCanvasProps) {
  const flow = useReactFlow();
  const openPageRef = useRef<(page: "web" | "screens", widget?: string) => void>(() => {});
  openPageRef.current = onOpenPage ?? (() => {});
  const openPage = useCallback((page: "web" | "screens", widget?: string) => openPageRef.current(page, widget), []);
  const [view, setView] = useState<LogicView | null>(null);
  const [observedBlocks, setObservedBlocks] = useState<Set<string>>(new Set());
  const [observedSignals, setObservedSignals] = useState<Set<string>>(new Set());
  useEffect(() => {
    if (!debugOn) {
      setObservedBlocks(new Set());
      setObservedSignals(new Set());
    }
  }, [debugOn]);
  const toggleObserved = (kind: "block" | "signal", value: string) => {
    const set = kind === "block" ? setObservedBlocks : setObservedSignals;
    set(prev => {
      const next = new Set(prev);
      if (debugObservationMode === "point" && next.has(value)) next.delete(value);
      else next.add(value);
      return next;
    });
    onDebugObservationMode?.("point");
  };
  const [loadError, setLoadError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  /** The open right-click menu and the input whose constant is being typed. */
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [constFor, setConstFor] = useState<{ block: string; port: ViewPort } | null>(null);
  /** The port whose link to another sheet is being chosen. */
  const [linkFor, setLinkFor] = useState<{ block: string; port: ViewPort; side: "in" | "out" } | null>(null);
  const [nodes, setNodes, onNodesChange] = useNodesState<BlockFlowNode>([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>([]);
  /** Selected block ids, kept outside the nodes so that a sheet change keeps the selection. */
  const selectedRef = useRef<Set<string>>(new Set());
  const clipboardRef = useRef<string | null>(null);
  const mousePosRef = useRef<{ x: number; y: number } | null>(null);
  const paneRef = useRef<HTMLDivElement>(null);
  /** Block to centre on once the focus request has switched the sheet. */
  const pendingCenter = useRef<string | null>(null);
  const viewRef = useRef<LogicView | null>(null);
  viewRef.current = view;

  /** New empty sheets: live in the editor until their first block or name (as `extra_sheets` in egui). */
  const [extra, setExtra] = useState<number[]>([]);
  /** The sheet whose window is open, and the tab a dragged block is over. */
  const [sheetDialog, setSheetDialog] = useState<number | null>(null);
  const [dropTab, setDropTab] = useState<number | null>(null);

  const sheets = view?.sheets ?? [];
  const numbers = useMemo(() => sheetNumbers(view?.sheets ?? [], view?.blocks ?? [], extra), [view, extra]);
  const sheet = numbers.includes(sheetProp) ? sheetProp : (numbers[0] ?? 1);
  const byId = useMemo(() => (view ? blocksById(view) : new Map<string, ViewBlock>()), [view]);
  const observedPorts = useMemo(() => view ? observationPorts(view, debugObservationMode, sheet, observedBlocks, observedSignals) : null,
    [view, debugObservationMode, sheet, observedBlocks, observedSignals]);
  useEffect(() => {
    if (!debugOn || !debugObservationAvailable || !view) return;
    void invoke("debug_observation", { ports: observedPorts }).catch(e => setToast(errorText(e)));
  }, [debugOn, debugObservationAvailable, view, observedPorts]);
  const sheetRef = useRef(sheet);
  sheetRef.current = sheet;
  const defaultZoomRef = useRef(defaultZoom);
  defaultZoomRef.current = defaultZoom;

  // Loads the logic of the project on start and after every edit.
  useEffect(() => {
    let cancelled = false;
    api
      .logicView()
      .then((v) => {
        if (cancelled) return;
        setView(v);
        setLoadError(null);
      })
      .catch((e: unknown) => {
        if (cancelled) return;
        setView(null);
        setLoadError(errorText(e));
      });
    return () => {
      cancelled = true;
    };
  }, [revision]);

  const centerOn = useCallback(
    (b: ViewBlock) => {
      void flow.setCenter(b.x + b.w / 2, b.y + b.h / 2, { zoom: flow.getZoom(), duration: 200 });
    },
    [flow],
  );

  // Rebuilds nodes and edges of the sheet, keeping the selection.
  useEffect(() => {
    if (!view) {
      setNodes([]);
      setEdges([]);
      return;
    }
    // A rebuilt sheet shows the simulation values at once, not from the next frame.
    const frame = simFrame();
    // A block found on another sheet: React Flow cleared the selection while the old sheet left.
    if (pendingCenter.current) selectedRef.current = new Set([pendingCenter.current]);
    setNodes(withSimNodes(buildNodes(view, sheet, selectedRef.current), frame, view.links));
    setEdges((prev) => buildEdges(view, sheet, new Set(prev.filter((e) => e.selected).map((e) => e.id))));
  }, [view, sheet, setNodes, setEdges]);

  // Simulation values go onto the nodes' data and the links' look; positions and selection stay.
  // Declared after the rebuild above, so it runs on the rebuilt nodes and links too.

  const applyDefaultView = useCallback(
    (choice?: LogicZoomChoice) => {
      const picked = choice ?? defaultZoomRef.current;
      const zoom = logicZoomFactor(picked);
      const center = sheetBlocksCenter(viewRef.current?.blocks ?? [], sheetRef.current);
      if (zoom === null) {
        if (center !== null) void flow.fitView({ padding: 0.15 });
        else void flow.setViewport({ x: 0, y: 0, zoom: 1 });
        return;
      }
      if (center !== null) void flow.setCenter(center.x, center.y, { zoom });
      else void flow.setViewport({ x: 0, y: 0, zoom });
    },
    [flow],
  );

  // Apply the default view when the project or sheet is shown; after a focus request, centre instead.
  const fitKey = view ? sheet : null;
  useEffect(() => {
    if (fitKey === null) return;
    const t = setTimeout(() => {
      const id = pendingCenter.current;
      pendingCenter.current = null;
      const target = id ? viewRef.current?.blocks.find((b) => b.id === id) : undefined;
      if (target) centerOn(target);
      else applyDefaultView();
    }, 0);
    return () => clearTimeout(t);
  }, [fitKey, centerOn, applyDefaultView]);

  const prevZoomRef = useRef(defaultZoom);
  useEffect(() => {
    if (prevZoomRef.current === defaultZoom) return;
    prevZoomRef.current = defaultZoom;
    if (viewRef.current) applyDefaultView(defaultZoom);
  }, [defaultZoom, applyDefaultView]);

  // A focus request from the tree: select the block, switch to its sheet and centre on it.
  // Runs once per request; the view and the sheet are read as they are at that moment.
  useEffect(() => {
    if (!focus) return;
    const target = viewRef.current ? findFocusBlock(viewRef.current.blocks, focus.target) : undefined;
    if (!target) {
      onFocusMissed();
      return;
    }
    showBlockRef.current(target);
  }, [focus]);

  /** Selects a block and centres on it, switching to its sheet first when needed. */
  const showBlock = (target: ViewBlock) => {
    if (target.sheet === sheet) {
      selectedRef.current = new Set([target.id]);
      setNodes((prev) => prev.map((n) => ({ ...n, selected: n.id === target.id })));
      centerOn(target);
    } else {
      pendingCenter.current = target.id;
      onSheetChange(target.sheet);
    }
  };
  const showBlockRef = useRef(showBlock);
  showBlockRef.current = showBlock;
  /** A click on the mark of a link to another sheet: a stable callback for the nodes. */
  const goToBlock = useCallback((id: string) => {
    const target = viewRef.current?.blocks.find((b) => b.id === id);
    if (target) showBlockRef.current(target);
  }, []);
  /** Menu of a cross-sheet mark: go to the other end, or delete the link. */
  const runBatchRef = useRef<(c: [string, Record<string, unknown>][]) => Promise<void>>(async () => {});
  const refMenu = useCallback(
    (x: number, y: number, block: string, ref: SheetRef) => {
      setMenu({
        x,
        y,
        items: [
          ref.page
            ? {
                label: ref.page === "web" ? "Открыть веб-страницу" : "Открыть экраны",
                onSelect: () => openPageRef.current(ref.page!, ref.block),
              }
            : { label: `Перейти на плату ${ref.sheet}`, onSelect: () => goToBlock(ref.block) },
          {
            label: "Удалить связь",
            danger: true,
            onSelect: () => void runBatchRef.current([["disconnect", { to: refInput(block, ref) }]]),
          },
        ],
      });
    },
    [goToBlock],
  );

  // Short messages of failed commands disappear by themselves.
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 6000);
    return () => clearTimeout(t);
  }, [toast]);

  /** A control of the simulation bar; a failure goes to the toast. */
  const runSim = useCallback(async (action: SimAction, stepMs?: number) => {
    try {
      await api.simControl(action, stepMs);
    } catch (e) {
      setToast(errorText(e));
    }
  }, []);

  const setSimSpeed = useCallback(async (speed: number) => {
    try {
      await api.simSpeed(speed);
    } catch (e) {
      setToast(errorText(e));
    }
  }, []);

  /** Runs edits in order, shows the first error, then reloads the logic once. */
  const runBatch = useCallback(
    async (commands: [string, Record<string, unknown>][]) => {
      try {
        await api.runCommands(commands.map(([name, args]) => ({ name, args })));
      } catch (e) {
        setToast(errorText(e));
      } finally {
        await onReload();
      }
    },
    [onReload],
  );

  /** A change of the sheets; a failure goes to the toast. Returns whether it went through. */
  const runSheetEdit = async (edit: SheetEdit): Promise<boolean> => {
    try {
      await api.sheetEdit(edit);
      return true;
    } catch (e) {
      setToast(errorText(e));
      return false;
    } finally {
      await onReload();
    }
  };

  const addSheet = () => {
    const n = nextSheet(numbers);
    setExtra((prev) => [...prev, n]);
    onSheetChange(n);
  };

  const moveSheet = async (n: number, delta: -1 | 1) => {
    const other = neighbour(numbers, n, delta);
    if (other === undefined) return;
    if (await runSheetEdit({ action: "swap", a: n, b: other })) {
      setExtra((prev) => swapExtra(prev, n, other));
      if (sheet === n) onSheetChange(other);
      else if (sheet === other) onSheetChange(n);
    }
  };

  const removeSheet = async (n: number) => {
    const blocks = view?.blocks.filter((b) => b.sheet === n).length ?? 0;
    const content = sheetHasContent(n, sheets, view?.blocks ?? []);
    if (content) {
      const what = blocks > 0 ? ` вместе с блоками (${blocks})` : "";
      if (!window.confirm(`Удалить плату ${n}${what}? Отменить можно через «Отменить».`)) return;
      if (!(await runSheetEdit({ action: "delete", number: n }))) return;
    }
    setExtra((prev) => prev.filter((x) => x !== n));
    if (sheet === n) onSheetChange(neighbour(numbers, n, -1) ?? neighbour(numbers, n, 1) ?? 1);
  };

  const applySheet = (n: number, v: SheetDialogValues) => {
    void runSheetEdit({ action: "set_info", number: n, ...v });
  };

  const showSheetMenu = (n: number, x: number, y: number) => {
    const items: MenuItem[] = [{ label: "Свойства платы…", onSelect: () => setSheetDialog(n) }];
    if (neighbour(numbers, n, -1) !== undefined) {
      items.push({ label: "Сдвинуть влево", onSelect: () => void moveSheet(n, -1) });
    }
    if (neighbour(numbers, n, 1) !== undefined) {
      items.push({ label: "Сдвинуть вправо", onSelect: () => void moveSheet(n, 1) });
    }
    items.push({ label: "Добавить плату", onSelect: addSheet });
    items.push({ label: "Удалить плату", danger: true, onSelect: () => void removeSheet(n) });
    setMenu({ x, y, items });
  };

  /** The sheet tab under the mouse, for a block dragged onto a tab. */
  const tabAt = (e: ReactMouseEvent | MouseEvent | TouchEvent): number | null => {
    if (!("clientX" in e)) return null;
    const el = document.elementFromPoint(e.clientX, e.clientY)?.closest(`[${SHEET_TAB_ATTR}]`);
    const n = el ? Number(el.getAttribute(SHEET_TAB_ATTR)) : NaN;
    return Number.isFinite(n) ? n : null;
  };

  // A link dragged from a port and held over another sheet's tab opens that sheet, so the link
  // can end on a block there (like a file held over a browser tab).
  const linkDrag = useRef<{ tab: number | null; timer: number | undefined; move: (e: PointerEvent) => void } | null>(
    null,
  );
  const onConnectStart = () => {
    const state = {
      tab: null as number | null,
      timer: undefined as number | undefined,
      move: (e: PointerEvent) => {
        const found = tabAt(e);
        const tab = found !== null && found !== sheetRef.current ? found : null;
        if (tab === state.tab) return;
        state.tab = tab;
        setDropTab(tab);
        window.clearTimeout(state.timer);
        if (tab !== null) {
          state.timer = window.setTimeout(() => {
            state.tab = null;
            setDropTab(null);
            onSheetChange(tab);
          }, TAB_HOLD_MS);
        }
      },
    };
    linkDrag.current = state;
    window.addEventListener("pointermove", state.move);
  };
  // The canvas may unmount mid-drag: drop the listener and the hold timer.
  useEffect(
    () => () => {
      const state = linkDrag.current;
      if (!state) return;
      window.removeEventListener("pointermove", state.move);
      window.clearTimeout(state.timer);
    },
    [],
  );
  const onConnectEnd = () => {
    const state = linkDrag.current;
    if (!state) return;
    window.removeEventListener("pointermove", state.move);
    window.clearTimeout(state.timer);
    linkDrag.current = null;
    setDropTab(null);
  };

  const onNodeDrag: OnNodeDrag<BlockFlowNode> = (event) => {
    const tab = tabAt(event);
    setDropTab(tab !== null && tab !== sheet ? tab : null);
  };

  runBatchRef.current = runBatch;

  const onNodeDragStop: OnNodeDrag<BlockFlowNode> = (event, node, dragged) => {
    setDropTab(null);
    if (debugOn) return;
    const group = dragged.length > 0 ? dragged : [node];
    // Dropped on another sheet's tab: the blocks move there, keeping their places on the sheet.
    const tab = tabAt(event);
    if (tab !== null && tab !== sheet) {
      void runBatch(
        group.flatMap((n) => {
          const b = byId.get(n.id);
          return b
            ? [["move_block", { id: n.id, x: b.x, y: b.y, sheet: tab }] as [string, Record<string, unknown>]]
            : [];
        }),
      );
      return;
    }
    const moved = group.filter((n) => {
      const b = byId.get(n.id);
      return b !== undefined && (b.x !== n.position.x || b.y !== n.position.y);
    });
    if (moved.length === 0) return;
    void runBatch(moved.map((n) => ["move_block", { id: n.id, x: n.position.x, y: n.position.y, sheet }]));
  };

  const onConnect = (c: Connection) => {
    const from = handlePort(c.sourceHandle, "out");
    const to = handlePort(c.targetHandle, "in");
    if (!from || !to || !c.source || !c.target) return;
    void runBatch([["connect", { from: `${c.source}.${from}`, to: `${c.target}.${to}` }]]);
  };

  /** An end of a link dragged to another port: the old link goes, the new one comes. */
  const onReconnect = (oldEdge: Edge, c: Connection) => {
    const from = handlePort(c.sourceHandle, "out");
    const to = handlePort(c.targetHandle, "in");
    if (!from || !to || !c.source || !c.target) return;
    const old = { from: `${oldEdge.source}.${handlePort(oldEdge.sourceHandle, "out")}`, to: oldEdge.id };
    void (async () => {
      try {
        await api.runCommand("disconnect", { to: oldEdge.id });
        try {
          await api.runCommand("connect", { from: `${c.source}.${from}`, to: `${c.target}.${to}` });
        } catch (e) {
          await api.runCommand("connect", old); // the new link is refused: the old one stays
          throw e;
        }
      } catch (e) {
        setToast(errorText(e));
      } finally {
        await onReload();
      }
    })();
  };

  /** A segment of a link was dragged: `x` the vertical one, `y` the horizontal (null: back to the automatic path). */
  const onBend = (to: string, axis: "x" | "y", value: number | null) =>
    void runBatch(
      axis === "x"
        ? [["set_wire_bend", { to, x: value }]]
        : [["set_wire_bend_y", { to, y: value }]],
    );

  const isValidConnection: IsValidConnection<Edge> = (c) =>
    handlePort(c.sourceHandle, "out") !== null && handlePort(c.targetHandle, "in") !== null;

  const onDelete: OnDelete<BlockFlowNode, Edge> = ({ nodes: removed, edges: removedEdges }) => {
    const removedIds = new Set(removed.map((n) => n.id));
    const commands: [string, Record<string, unknown>][] = [];
    // A tag stays in the project when its block leaves the sheet; other blocks are removed.
    for (const n of removed) commands.push(["delete_from_sheet", { id: n.id }]);
    // Links of a removed block go with it; only the others are disconnected.
    for (const e of removedEdges) {
      if (removedIds.has(e.source) || removedIds.has(e.target)) continue;
      commands.push(["disconnect", { to: e.id }]);
    }
    if (commands.length > 0) void runBatch(commands);
  };

  /** Ctrl+A: every block of the sheet becomes selected (the latest closure, read by the key handler). */
  const selectAllRef = useRef(() => {});
  selectAllRef.current = () => {
    selectedRef.current = new Set(nodes.map((n) => n.id));
    setNodes((prev) => prev.map((n) => ({ ...n, selected: true })));
  };

  const onSelect = ({ nodes: selected }: { nodes: BlockFlowNode[] }) => {
    selectedRef.current = new Set(selected.map((n) => n.id));
  };

  // Ctrl+C / Ctrl+V for selected blocks on the active sheet.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || isTextInput(e.target)) return;
      const code = e.code ?? "";
      const key = e.key.toLowerCase();
      if (code === "KeyA" || (!code && key === "a")) {
        // Text selected in a message wins over selecting blocks.
        if (window.getSelection()?.toString()) return;
        e.preventDefault();
        selectAllRef.current();
        return;
      }
      if (code === "KeyC" || (!code && key === "c")) {
        // Text selected in a message wins over copying blocks.
        if (selectedRef.current.size === 0 || window.getSelection()?.toString()) return;
        e.preventDefault();
        void api
          .logicCopy([...selectedRef.current])
          .then((text) => {
            clipboardRef.current = text;
            void navigator.clipboard?.writeText(text).catch(() => {});
          })
          .catch((err: unknown) => setToast(errorText(err)));
        return;
      }
      if (code === "KeyV" || (!code && key === "v")) {
        e.preventDefault();
        void (async () => {
          let text = "";
          try {
            text = (await navigator.clipboard?.readText()) ?? "";
          } catch {
            // Clipboard read permission may be denied outside focus; fallback to in-app buffer.
          }
          if (!text) text = clipboardRef.current ?? "";
          if (!text) return;
          const rect = paneRef.current?.getBoundingClientRect();
          const screenPt = mousePosRef.current ?? (rect ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 } : { x: 200, y: 200 });
          const p = flow.screenToFlowPosition(screenPt);
          const ids = await api.logicPaste(text, sheet, snapToGrid(p.x), snapToGrid(p.y));
          if (ids.length > 0) {
            selectedRef.current = new Set(ids);
            await onReload();
          }
        })().catch((err: unknown) => setToast(errorText(err)));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [flow, onReload, sheet]);

  /** Turns menu entries into items of the popup: commands run in one batch, windows open. */
  const showMenu = (
    x: number,
    y: number,
    entries: CanvasMenuEntry[],
    target: { block: string; port?: ViewPort; side?: "in" | "out" },
  ) => {
    if (debugOn) {
      const items: MenuItem[] = [];
      if (target.port) {
        const key = target.block + "." + target.port.name;
        const signal = target.side === "out" ? key : view?.links.find(l => l.to === key)?.from;
        if (signal && debugObservationAvailable) {
          items.push({
            label: observedSignals.has(signal) && debugObservationMode === "point" ? "Убрать сигнал из наблюдения" : "Добавить сигнал в наблюдение",
            onSelect: () => toggleObserved("signal", signal),
          });
        }
        if (signal && target.port.ty !== "string") items.push({
          label: "Добавить на график",
          onSelect: () => void invoke("open_plot", { port: signal }).catch(e => setToast(errorText(e))),
        });
      } else {
        if (debugObservationAvailable) items.push({
          label: observedBlocks.has(target.block) && debugObservationMode === "point" ? "Убрать блок из наблюдения" : "Наблюдать блок и его связи",
          onSelect: () => toggleObserved("block", target.block),
        });
        if (onOpenDebugParams) items.push({ label: "Свойства…", onSelect: () => onOpenDebugParams(target.block) });
      }
      if (items.length) setMenu({ x, y, items });
      return;
    }
    if (entries.length === 0) return;
    const items: MenuItem[] = entries.map((entry) => ({
      label: entry.label,
      danger: entry.danger,
      onSelect: () => {
        if (entry.commands) void runBatch(entry.commands);
        else if (entry.open === "properties") onOpenProperties(target.block);
        else if (entry.open === "const" && target.port) {
          setConstFor({ block: target.block, port: target.port });
        } else if (entry.open === "link" && target.port && target.side) {
          setLinkFor({ block: target.block, port: target.port, side: target.side });
        }
      },
    }));
    setMenu({ x, y, items });
  };

  // Right click on a block: the whole selection when the block is part of it, as in egui.
  const onNodeContextMenu = (e: ReactMouseEvent, node: BlockFlowNode) => {
    e.preventDefault();
    const ids = selectedRef.current.has(node.id) ? [...selectedRef.current] : [node.id];
    const group = ids.flatMap((id) => {
      const b = byId.get(id);
      return b ? [{ id, x: b.x, y: b.y }] : [];
    });
    showMenu(e.clientX, e.clientY, blockMenu(group, sheets, sheet), { block: node.id });
  };

  const onEdgeContextMenu = (e: ReactMouseEvent, edge: Edge) => {
    e.preventDefault();
    if (debugOn) {
      const link = view?.links.find(l => l.to === edge.id);
      if (!link) return;
      const signal = link.from;
      const items: MenuItem[] = [];
      if (debugObservationAvailable) items.push({
        label: observedSignals.has(signal) && debugObservationMode === "point" ? "Убрать сигнал из наблюдения" : "Добавить сигнал в наблюдение",
        onSelect: () => toggleObserved("signal", signal),
      });
      if (link.ty !== "string") items.push({
        label: "Добавить на график",
        onSelect: () => void invoke("open_plot", { port: signal }).catch(e => setToast(errorText(e))),
      });
      if (items.length) setMenu({ x: e.clientX, y: e.clientY, items });
      return;
    }
    showMenu(e.clientX, e.clientY, linkMenu(edge.id), { block: edge.target });
  };

  const onPortMenu = useCallback<PortMenuFn>((e, block, port, side) => {
    showMenuRef.current(e.clientX, e.clientY, portMenu(block, port, side), { block, port, side });
  }, []);
  // The port menu is a stable callback for the nodes; it reaches the current state through a ref.
  const showMenuRef = useRef(showMenu);
  showMenuRef.current = showMenu;

  const onDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!DROP_TYPES.some((t) => e.dataTransfer.types.includes(t))) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };

  /** Drop of a library block, a tag or a variable; with Shift a variable is written. */
  const onDrop = (e: DragEvent<HTMLDivElement>) => {
    const kind = e.dataTransfer.getData(LIBRARY_DRAG_TYPE);
    const tag = e.dataTransfer.getData(TAG_DRAG_TYPE);
    const variable = e.dataTransfer.getData(VAR_DRAG_TYPE);
    const structure = e.dataTransfer.getData(STRUCT_DRAG_TYPE);
    const uart = e.dataTransfer.getData(UART_DRAG_TYPE);
    if (!kind && !tag && !variable && !structure && !uart) return;
    e.preventDefault();
    const p = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    const x = snapToGrid(p.x);
    const y = snapToGrid(p.y);
    if (uart) {
      if (uart !== "1" && uart !== "2") return;
      void api
        .busEdit({ action: "uart_place", number: Number(uart), sheet, x, y })
        .catch((err: unknown) => setToast(errorText(err)))
        .finally(() => void onReload());
    } else if (structure) {
      // A structure dropped from the tree: its «Структура: чтение» block, as in egui.
      void api
        .dataEdit({ action: "add_struct_block", kind: "struct_unpack", name: structure, sheet, x, y })
        .catch((err: unknown) => setToast(errorText(err)))
        .finally(() => void onReload());
    } else if (kind) {
      void runBatch([["add_block", { type: kind, sheet, x, y }]]);
    } else if (tag) {
      void runBatch([["place_on_sheet", { id: tag, sheet, x, y }]]);
    } else {
      void runBatch([["add_variable_block", { var: variable, write: e.shiftKey, sheet, x, y }]]);
    }
  };

  return (
    <GoToBlockContext.Provider value={goToBlock}>
      <OpenPageContext.Provider value={openPage}>
        <SheetRefMenuContext.Provider value={refMenu}>
          <SimSetContext.Provider value={onSimSet}>
            <PortMenuContext.Provider value={onPortMenu}>
              <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                {view && (
                  <SheetTabs
                    numbers={numbers}
                    infos={sheets}
                    current={sheet}
                    dropTarget={dropTab}
                    onSelect={onSheetChange}
                    onEdit={setSheetDialog}
                    onMenu={showSheetMenu}
                    onAdd={addSheet}
                  />
                )}
                {simOn && <LiveSimBar onControl={runSim} onSpeed={setSimSpeed} />}
                <SimValues setNodes={setNodes} links={view?.links} />

                <div
                  ref={paneRef}
                  className="relative min-h-0 flex-1"
                  onMouseMove={(e) => {
                    mousePosRef.current = { x: e.clientX, y: e.clientY };
                  }}
                  onDragOver={onDragOver}
                  onDrop={onDrop}
                >
                  {loadError ? (
                    <div className="flex h-full items-center justify-center p-6">
                      <div role="alert" className="max-w-md text-center text-sm text-destructive">
                        {loadError}
                      </div>
                    </div>
                  ) : (
                    <WireBendContext.Provider value={onBend}>
                    <PulseProvider>
                    <ObservedBlocksContext.Provider value={debugOn && debugObservationMode === "point" ? observedBlocks : EMPTY_OBSERVED}>
                    <ReactFlow
                      className="logic-canvas"
                      nodes={nodes}
                      edges={edges}
                      nodesDraggable={!debugOn}
                      onNodesChange={(changes) => {
                        if (debugOn) {
                          for (const change of changes.getByType("position")) changes.remove(change);
                        }
                        if (!changes.isEmpty()) onNodesChange(changes);
                      }}
                      onEdgesChange={onEdgesChange}
                      nodeTypes={nodeTypes}
                      edgeTypes={edgeTypes}
                      onNodeDrag={debugOn ? undefined : onNodeDrag}
                      onNodeDragStop={onNodeDragStop}
                      onConnect={onConnect}
                      onReconnect={onReconnect}
                      onConnectStart={onConnectStart}
                      onConnectEnd={onConnectEnd}
                      isValidConnection={isValidConnection}
                      onDelete={onDelete}
                      onSelectionChange={onSelect}
                      onNodeDoubleClick={(_event, node) => {
                        const block = byId.get(node.id);
                        if (block?.page) openPageRef.current(block.page, block.id);
                        else if (debugOn) onOpenDebugParams?.(node.id);
                        else onOpenProperties(node.id);
                      }}
                      onNodeContextMenu={onNodeContextMenu}
                      onEdgeContextMenu={onEdgeContextMenu}
                      // No browser menu over the sheet: it has nothing for the schema.
                      onPaneContextMenu={(e) => e.preventDefault()}
                      zoomOnDoubleClick={false}
                      snapToGrid
                      snapGrid={[10, 10]}
                      selectionOnDrag
                      panOnDrag={[1, 2]}
                      selectionMode={SelectionMode.Partial}
                      deleteKeyCode="Delete"
                      minZoom={0.2}
                      defaultViewport={{ x: 0, y: 0, zoom: logicZoomFactor(defaultZoom) ?? 1 }}
                      forceColorMode={dark ? "dark" : "light"}
                      style={{ backgroundColor: "var(--md-surface)" }}
                    >
                      <Background gap={10} size={1} bgColor="var(--md-surface)" color={dark ? "#3f4450" : "#cfd3db"} />
                      <Controls showInteractive={false} showFitView={false}>
                        <ControlButton
                          className="react-flow__controls-fitview"
                          onClick={() => applyDefaultView()}
                          title={`Сбросить масштаб (${logicZoomLabel(defaultZoom)})`}
                          aria-label={`Сбросить масштаб (${logicZoomLabel(defaultZoom)})`}
                        >
                          <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 30">
                            <path d="M3.692 4.63c0-.53.4-.938.939-.938h5.215V0H4.708C2.13 0 0 2.054 0 4.63v5.216h3.692V4.631zM27.354 0h-5.2v3.692h5.17c.53 0 .984.4.984.939v5.215H32V4.631A4.624 4.624 0 0027.354 0zm.954 24.83c0 .532-.4.94-.939.94h-5.215v3.768h5.215c2.577 0 4.631-2.13 4.631-4.707v-5.139h-3.692v5.139zm-23.677.94c-.531 0-.939-.4-.939-.94v-5.138H0v5.139c0 2.577 2.13 4.707 4.708 4.707h5.138V25.77H4.631z" />
                          </svg>
                        </ControlButton>
                      </Controls>
                      {(simOn || debugOn) && <FlowPulses />}
                      {debugOn && view && <VisibleOutputs view={view} sheet={sheet} pane={paneRef} />}
                    </ReactFlow>
                    </ObservedBlocksContext.Provider>
                    </PulseProvider>
                    </WireBendContext.Provider>
                  )}

                  {toast && (
                    <div
                      role="alert"
                      className="absolute bottom-3 left-3 z-10 max-w-md rounded-md bg-destructive px-3 py-2 text-sm text-destructive-foreground shadow-md"
                    >
                      {toast}
                    </div>
                  )}
                </div>
              </div>

              {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
              {sheetDialog !== null && (
                <SheetDialog
                  number={sheetDialog}
                  info={sheets.find((s) => s.number === sheetDialog)}
                  onApply={(v) => applySheet(sheetDialog, v)}
                  onClose={() => setSheetDialog(null)}
                />
              )}
              {linkFor && view && (
                <LinkSheetDialog
                  view={view}
                  {...linkFor}
                  onLink={(from, to) => void runBatch([["connect", { from, to }]])}
                  onClose={() => setLinkFor(null)}
                />
              )}
              {constFor && (
                <ConstDialog
                  block={constFor.block}
                  port={constFor.port}
                  onApply={(value) =>
                    void runBatch([["set_input_const", { input: `${constFor.block}.${constFor.port.name}`, value }]])
                  }
                  onClose={() => setConstFor(null)}
                />
              )}
            </PortMenuContext.Provider>
          </SimSetContext.Provider>
        </SheetRefMenuContext.Provider>
      </OpenPageContext.Provider>
    </GoToBlockContext.Provider>
  );
}

/** The logic sheets: one sheet at a time, chosen by the tabs above it. */
export function LogicCanvas(props: LogicCanvasProps) {
  return (
    <ReactFlowProvider>
      <CanvasInner {...props} />
    </ReactFlowProvider>
  );
}
