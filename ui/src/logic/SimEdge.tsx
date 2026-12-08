import { createContext, useContext, useEffect, useRef, useState } from "react";
import {
  BaseEdge,
  EdgeLabelRenderer,
  getSmoothStepPath,
  useReactFlow,
  type Edge,
  type EdgeProps,
} from "@xyflow/react";
import { simEdgeLook } from "@crab/shared/logic/simFormat";
import { useSimHz, useSimValue } from "@/logic/simStore";

/** Corner radius of the link bends. */
export const EDGE_RADIUS = 4;

/** Length of the straight stub that leaves a port before the link turns (React Flow's default is 20). */
export const EDGE_STUB = 10;

/** Saves a dragged vertical segment of a link (`null`: automatic path again). */
export const WireBendContext = createContext<
  (to: string, x: number | null) => void
>(() => {});

const GRID = 10;

export interface SimEdgeData extends Record<string, unknown> {
  /** Hand-set x of the vertical segment, sheet px. */
  bend?: number;
  /** The source output, `"block.port"`: its simulation value sets the look of the link. */
  source: string;
}

export type SimFlowEdge = Edge<SimEdgeData, "sim">;

/**
 * A link of the logic: a smooth-step path whose width follows the simulation value of its source.
 * The link reads the value from the frame store itself, so a frame redraws only the links whose
 * bool flipped; rewriting the edge array on every frame made React Flow redo all links and stutter.
 */
export function SimEdge({
  id,
  sourceX,
  sourceY,
  sourcePosition,
  targetX,
  targetY,
  targetPosition,
  style,
  markerEnd,
  interactionWidth,
  selected,
  data,
}: EdgeProps<SimFlowEdge>) {
  const onBend = useContext(WireBendContext);
  const { screenToFlowPosition } = useReactFlow();
  const [drag, setDrag] = useState<number | null>(null);
  // Distance from the pointer to the handle centre at the grab, so the line does not jump to the pointer.
  const grab = useRef<number | null>(null);
  // The saved position arrives with the reloaded view; until then the line stays where it was dropped
  // (clearing it at once showed the old route for a moment).
  useEffect(() => {
    if (grab.current === null) setDrag(null);
  }, [data]);
  // A link running forward has a vertical segment to drag; a link running back keeps its own route.
  const forward = targetX > sourceX + 2 * GRID;
  const clamp = (x: number) =>
    Math.min(Math.max(x, sourceX + GRID), targetX - GRID);
  // A saved bend can end up outside the link once a block is moved.
  const saved = drag ?? data?.bend;
  const bend = saved === undefined ? undefined : clamp(saved);
  const value = useSimValue(data?.source ?? "");
  const hz = useSimHz(data?.source ?? "");
  const [path, labelX, labelY] = getSmoothStepPath({
    sourceX,
    sourceY,
    sourcePosition,
    targetX,
    targetY,
    targetPosition,
    borderRadius: EDGE_RADIUS,
    offset: EDGE_STUB,
    centerX: forward ? bend : undefined,
  });
  const look = simEdgeLook(value === undefined ? undefined : { value, hz });
  const startDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    grab.current = labelX - screenToFlowPosition({ x: e.clientX, y: e.clientY }).x;
  };
  const moveDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    setDrag(
      clamp(
        Math.round(
          (screenToFlowPosition({ x: e.clientX, y: e.clientY }).x + (grab.current ?? 0)) / GRID,
        ) * GRID,
      ),
    );
  };
  const endDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    e.currentTarget.releasePointerCapture(e.pointerId);
    grab.current = null;
    if (drag !== null) onBend(id, drag);
  };
  return (
    <>
      <BaseEdge
        id={id}
        path={path}
        markerEnd={markerEnd}
        interactionWidth={interactionWidth}
        // A fast bool runs as a moving dash: at ~30 frames a second its flips would look like stutter.
        className={look.flow ? "sim-edge-flow" : undefined}
        style={{ ...style, strokeWidth: look.width, opacity: look.opacity }}
      />
      {forward && (selected || drag !== null) && (
        <EdgeLabelRenderer>
          <div
            title="Потяните, чтобы сдвинуть линию; двойной щелчок — вернуть путь"
            className="nodrag nopan absolute size-3 cursor-ew-resize rounded-sm border border-primary bg-background"
            style={{
              transform: `translate(-50%, -50%) translate(${drag ?? labelX}px, ${labelY}px)`,
              pointerEvents: "all",
              // Above the edge layer, or a click lands on the link and not on the handle.
              zIndex: 1000,
            }}
            onPointerDown={startDrag}
            onPointerMove={moveDrag}
            onPointerUp={endDrag}
            onDoubleClick={() => data?.bend !== undefined && onBend(id, null)}
          />
        </EdgeLabelRenderer>
      )}
    </>
  );
}
