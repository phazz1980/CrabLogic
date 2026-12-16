import { createContext, useContext, useEffect, useRef, useState } from "react";
import {
  BaseEdge,
  EdgeLabelRenderer,
  getSmoothStepPath,
  useReactFlow,
  type Edge,
  type EdgeProps,
} from "@xyflow/react";
import { WirePulses } from "@/logic/WirePulses";
import { EDGE_RADIUS, EDGE_STUB, GRID, wireShape, type LaidWire } from "@/logic/wireShape";

/** Saves a dragged segment of a link: `x` the vertical one, `y` the horizontal one (`null`: automatic path). */
export const WireBendContext = createContext<
  (to: string, axis: "x" | "y", value: number | null) => void
>(() => {});

export interface SimEdgeData extends Record<string, unknown> {
  /** Hand-set x of the vertical segment, sheet px. */
  bend?: number;
  /** Hand-set y of the horizontal segment, sheet px. */
  bendY?: number;
  /** The wire laid around the blocks, sheet px; used while no segment is set by hand. */
  laid?: LaidWire;
  /** The source output, `"block.port"`: its simulation value sets the look of the link. */
  source: string;
  pulseOffset?: number;
  pulseSpeed?: number;
}

export type SimFlowEdge = Edge<SimEdgeData, "sim">;

const snap = (v: number) => Math.round(v / GRID) * GRID;

/**
 * A link of the logic: a steady smooth-step path with a separate pulse overlay.
 * Signal samples update only the overlay; the edge array and hit path stay stable.
 * Two handles move the segments by hand: the vertical one (forward links) and the horizontal one.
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
  // Values dragged by hand, shown until the view is saved and comes back with the data.
  const [dragX, setDragX] = useState<number | null>(null);
  const [dragY, setDragY] = useState<number | null>(null);
  // Distance from the pointer to the handle centre at the grab, so the line does not jump to the pointer.
  const grabX = useRef<number | null>(null);
  const grabY = useRef<number | null>(null);
  // The saved position arrives with the reloaded view; until then the line stays where it was dropped
  // (clearing it at once showed the old route for a moment).
  useEffect(() => {
    if (grabX.current === null) setDragX(null);
    if (grabY.current === null) setDragY(null);
  }, [data]);
  // A link going forward keeps its vertical segment inside the two stubs.
  const clampX = (x: number) => Math.min(Math.max(x, sourceX + GRID), targetX - GRID);
  const shape = wireShape(
    { x: sourceX, y: sourceY },
    { x: targetX, y: targetY },
    dragX ?? data?.bend,
    dragY ?? data?.bendY,
    data?.laid,
  );
  const path =
    shape.path ??
    getSmoothStepPath({
      sourceX,
      sourceY,
      sourcePosition,
      targetX,
      targetY,
      targetPosition,
      borderRadius: EDGE_RADIUS,
      offset: EDGE_STUB,
      centerX: shape.centerX,
      centerY: shape.centerY,
    })[0];
  const flow = (e: React.PointerEvent<HTMLDivElement>) =>
    screenToFlowPosition({ x: e.clientX, y: e.clientY });
  const startDragX = (e: React.PointerEvent<HTMLDivElement>) => {
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    grabX.current = (shape.vertical?.x ?? 0) - flow(e).x;
  };
  const moveDragX = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    setDragX(clampX(snap(flow(e).x + (grabX.current ?? 0))));
  };
  const endDragX = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    e.currentTarget.releasePointerCapture(e.pointerId);
    grabX.current = null;
    if (dragX !== null) onBend(id, "x", dragX);
  };
  const startDragY = (e: React.PointerEvent<HTMLDivElement>) => {
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    grabY.current = shape.horizontal.y - flow(e).y;
  };
  const moveDragY = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    setDragY(snap(flow(e).y + (grabY.current ?? 0)));
  };
  const endDragY = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    e.currentTarget.releasePointerCapture(e.pointerId);
    grabY.current = null;
    if (dragY !== null) onBend(id, "y", dragY);
  };
  const handleClass =
    "nodrag nopan absolute size-3 rounded-sm border border-primary bg-background";
  // Above the edge layer, or a click lands on the link and not on the handle.
  const handleStyle = (x: number, y: number) => ({
    transform: `translate(-50%, -50%) translate(${x}px, ${y}px)`,
    pointerEvents: "all" as const,
    zIndex: 1000,
  });
  const showHandles = selected || dragX !== null || dragY !== null;
  return (
    <>
      <BaseEdge
        id={id}
        path={path}
        markerEnd={markerEnd}
        interactionWidth={interactionWidth}
        style={style}
      />
      {data?.source && (
        <WirePulses
          source={data.source}
          path={path}
          color={String(style?.stroke ?? "currentColor")}
          offset={shape.junction ? data.pulseOffset : 0}
          speed={data.pulseSpeed}
        />
      )}
      {shape.junction && (
        <circle cx={shape.junction.x} cy={shape.junction.y} r={3} fill={String(style?.stroke ?? "currentColor")} />
      )}
      {showHandles && (
        <EdgeLabelRenderer>
          {shape.vertical && (
            <div
              title="Потяните, чтобы сдвинуть линию; двойной щелчок — вернуть путь"
              className={`${handleClass} cursor-ew-resize`}
              style={handleStyle(shape.vertical.x, shape.vertical.y)}
              onPointerDown={startDragX}
              onPointerMove={moveDragX}
              onPointerUp={endDragX}
              onDoubleClick={() => data?.bend !== undefined && onBend(id, "x", null)}
            />
          )}
          <div
            title="Потяните, чтобы сдвинуть горизонтальный участок; двойной щелчок — вернуть путь"
            className={`${handleClass} cursor-ns-resize`}
            style={handleStyle(shape.horizontal.x, shape.horizontal.y)}
            onPointerDown={startDragY}
            onPointerMove={moveDragY}
            onPointerUp={endDragY}
            onDoubleClick={() => data?.bendY !== undefined && onBend(id, "y", null)}
          />
        </EdgeLabelRenderer>
      )}
    </>
  );
}
