import { createSignal, For, onSettled, Show } from "solid-js";
import {
  Background,
  Controls,
  createEdgeStore,
  createNodeStore,
  type Connection,
  type EdgeConnection,
  type EdgeTypes,
  MiniMap,
  Panel,
  SolidFlow,
  type NodeTypes,
  ViewportPortal,
  type SolidFlowNode,
} from "@dschz/solid-flow";
import * as api from "@crab/shared/api";
import type { LogicView, OrderLink, ViewBlock } from "@crab/shared/api";
import { loadLayout, type Layout, type World } from "@crab/shared/layout/index";
import { handlePort } from "@crab/shared/logic/ports";
import BlockNode from "./BlockNode";
import { buildEdges, buildNodes, firstSheet } from "./flow";
import RouteEdge from "./RouteEdge";

const nodeTypes = { block: BlockNode } satisfies NodeTypes;
const edgeTypes = { route: RouteEdge } satisfies EdgeTypes;

/** The parts of a node or an edge the handlers read; the flow passes richer objects. */
type NodeRef = { id: string; position: { x: number; y: number } };
type EdgeRef = { id: string; source: string; target: string };

/** Grid of the block placement and of the background dots (L16, L17). */
const GRID = 10;

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

/** Whether the focus is in a text field, where Ctrl+Z and Delete belong to the field. */
function inTextField(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && target.closest("input, textarea, select, [contenteditable='true']") !== null;
}

export default function LogicCanvas() {
  const [nodes, setNodes] = createNodeStore<typeof nodeTypes>([]);
  const [edges, setEdges] = createEdgeStore<typeof edgeTypes>([]);
  const [error, setError] = createSignal<string | null>(null);
  const [dark, setDark] = createSignal(document.documentElement.classList.contains("dark"));
  /** Blocks of the sheet shown by their id, for the positions before a drag. */
  let blocks = new Map<string, ViewBlock>();
  let sheet = 1;
  /** The number of each block in the scan, shown in its corner (specs/canvas-rules). */
  const [showOrder, setShowOrder] = createSignal(true);
  /** «Выполнить после» links of the sheet shown, as pairs of block boxes. */
  const [orderLinks, setOrderLinks] = createSignal<{ link: OrderLink; after: ViewBlock; before: ViewBlock }[]>([]);
  /** Where the dragged block lands: the nearest free place by the rules of `crab-layout`. */
  const [ghost, setGhost] = createSignal<{ x: number; y: number; w: number; h: number } | null>(null);
  let layout: Layout | null = null;

  /** Reads the logic and rebuilds the nodes and links of the sheet shown. */
  async function reload() {
    try {
      const view: LogicView = await api.logicView();
      sheet = firstSheet(view);
      blocks = new Map(view.blocks.filter((b) => b.sheet === sheet).map((b) => [b.id, b]));
      setNodes(() => buildNodes(view, sheet) as SolidFlowNode<typeof nodeTypes>[]);
      setEdges(() => buildEdges(view, sheet));
      setOrderLinks(
        (view.order_links ?? []).flatMap((link) => {
          const after = blocks.get(link.after);
          const before = blocks.get(link.before);
          return after && before ? [{ link, after, before }] : [];
        }),
      );
    } catch (e) {
      setError(errorText(e));
    }
  }

  /** Runs edits in order, shows the first error, then reloads the logic once (L33). */
  async function runBatch(commands: [string, Record<string, unknown>][]) {
    setError(null);
    try {
      for (const [name, args] of commands) {
        await api.runCommand(name, args);
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      await reload();
    }
  }

  async function undoRedo(step: () => Promise<unknown>) {
    setError(null);
    try {
      await step();
    } catch (e) {
      setError(errorText(e));
    }
    await reload();
  }

  /** Shows where a single dragged block will stand; the backend puts it there on the drop. */
  const onNodeDrag = ({ targetNode, nodes: dragged }: { targetNode: NodeRef | null; nodes: NodeRef[] }) => {
    const b = targetNode ? blocks.get(targetNode.id) : undefined;
    if (!layout || !targetNode || !b || dragged.length > 1) return setGhost(null);
    const world: World = {
      blocks: [...blocks.values()]
        .map((o) => ({
          id: o.id,
          sheet,
          rect: o.id === b.id ? { x: targetNode.position.x, y: targetNode.position.y, w: o.w, h: o.h } : { x: o.x, y: o.y, w: o.w, h: o.h },
          ports: [],
        }))
        .sort((p, q) => (p.id < q.id ? -1 : p.id > q.id ? 1 : 0)),
      nets: [],
    };
    const [x, y] = layout.freeSpot(world, b.id, [targetNode.position.x, targetNode.position.y]);
    setGhost({ x, y, w: b.w, h: b.h });
  };

  const onNodeDragStop = ({ targetNode, nodes: dragged }: { targetNode: NodeRef | null; nodes: NodeRef[] }) => {
    const spot = ghost();
    setGhost(null);
    let group = dragged.length > 0 ? dragged : targetNode ? [targetNode] : [];
    // A single block lands where the ghost showed (the backend applies the same rule).
    if (spot && group.length === 1) group = [{ id: group[0].id, position: { x: spot.x, y: spot.y } }];
    const moved = group.filter((n) => {
      const b = blocks.get(n.id);
      return b !== undefined && (b.x !== n.position.x || b.y !== n.position.y);
    });
    if (moved.length === 0) return;
    void runBatch(moved.map((n) => ["move_block", { id: n.id, x: n.position.x, y: n.position.y, sheet }]));
  };

  const isValidConnection = (c: { sourceHandle?: string | null; targetHandle?: string | null }) =>
    handlePort(c.sourceHandle, "out") !== null && handlePort(c.targetHandle, "in") !== null;

  const onConnect = (c: EdgeConnection | Connection) => {
    const from = handlePort(c.sourceHandle, "out");
    const to = handlePort(c.targetHandle, "in");
    if (!from || !to || !c.source || !c.target) return;
    void runBatch([["connect", { from: `${c.source}.${from}`, to: `${c.target}.${to}` }]]);
  };

  const onDelete = ({ nodes: removed, edges: removedEdges }: { nodes: NodeRef[]; edges: EdgeRef[] }) => {
    const removedIds = new Set(removed.map((n) => n.id));
    const commands: [string, Record<string, unknown>][] = [];
    // A tag stays in the project when its block leaves the sheet.
    for (const n of removed) commands.push(["delete_from_sheet", { id: n.id }]);
    // Links of a removed block go with it; only the others are disconnected.
    for (const e of removedEdges) {
      if (removedIds.has(e.source) || removedIds.has(e.target)) continue;
      commands.push(["disconnect", { to: e.id }]);
    }
    if (commands.length > 0) void runBatch(commands);
  };

  onSettled(() => {
    void reload();
    loadLayout().then(
      (l) => (layout = l),
      () => (layout = null),
    );

    const onKey = (e: KeyboardEvent) => {
      if (inTextField(e.target) || !(e.ctrlKey || e.metaKey) || e.altKey) return;
      const key = e.key.toLowerCase();
      const isZ = e.code ? e.code === "KeyZ" : key === "z";
      const isY = e.code ? e.code === "KeyY" : key === "y";
      if (isZ && !e.shiftKey) {
        e.preventDefault();
        void undoRedo(api.undo);
      } else if (isY || (isZ && e.shiftKey)) {
        e.preventDefault();
        void undoRedo(api.redo);
      }
    };
    window.addEventListener("keydown", onKey);

    // The app theme marks dark mode with the `dark` class on <html> (ui-shared/src/theme/apply.ts).
    const observer = new MutationObserver(() => setDark(document.documentElement.classList.contains("dark")));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });

    return () => {
      window.removeEventListener("keydown", onKey);
      observer.disconnect();
    };
  });

  return (
    <div class={["relative h-full w-full", { "hide-order": !showOrder() }]}>
      <SolidFlow
        class="h-full w-full"
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        fitView
        minZoom={0.2}
        snapGrid={[GRID, GRID]}
        zoomOnDoubleClick={false}
        deleteKey="Delete"
        forceColorMode={dark() ? "dark" : "light"}
        isValidConnection={isValidConnection}
        onConnect={onConnect}
        onNodeDrag={onNodeDrag}
        onNodeDragStop={onNodeDragStop}
        onDelete={onDelete}
      >
        <Background variant="dots" gap={GRID} />
        <ViewportPortal target="back">
          <svg class="pointer-events-none absolute top-0 left-0 overflow-visible" width="1" height="1">
            <defs>
              <marker id="order-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
                <path d="M0 0L8 4L0 8z" fill="var(--color-muted-foreground)" />
              </marker>
            </defs>
            {/* «Выполнить после»: dashed, from the block that runs first to the one after it. */}
            <For each={orderLinks()}>
              {(o) => (
                <line
                  x1={o.before.x + o.before.w / 2}
                  y1={o.before.y + o.before.h / 2}
                  x2={o.after.x + o.after.w / 2}
                  y2={o.after.y + o.after.h / 2}
                  stroke="var(--color-muted-foreground)"
                  stroke-dasharray="6 4"
                  stroke-width="1.5"
                  marker-end="url(#order-arrow)"
                >
                  <title>
                    «{o.link.after}» выполняется после «{o.link.before}»
                  </title>
                </line>
              )}
            </For>
            <Show when={ghost()}>
              {(g) => (
                <rect
                  x={g().x}
                  y={g().y}
                  width={g().w}
                  height={g().h}
                  rx="4"
                  fill="none"
                  stroke="var(--color-primary)"
                  stroke-dasharray="4 3"
                />
              )}
            </Show>
          </svg>
        </ViewportPortal>
        <Panel position="top-right">
          <button
            type="button"
            class="h-6 rounded border border-border bg-card px-2 text-xs text-card-foreground hover:bg-accent/60"
            aria-pressed={showOrder() ? "true" : "false"}
            title="Номера порядка выполнения на блоках"
            onClick={() => setShowOrder((v) => !v)}
          >
            #N
          </button>
        </Panel>
        <Controls />
        <MiniMap pannable zoomable />
      </SolidFlow>
      <Show when={error()}>
        <div role="alert" class="pointer-events-none absolute bottom-2 left-2 text-xs text-destructive">
          {error()}
        </div>
      </Show>
    </div>
  );
}
