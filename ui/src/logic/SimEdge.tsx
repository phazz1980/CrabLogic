import { BaseEdge, getSmoothStepPath, type Edge, type EdgeProps } from "@xyflow/react";
import { simEdgeLook } from "@crab/shared/logic/simFormat";
import { useSimHz, useSimValue } from "@/logic/simStore";

/** Corner radius of the link bends. */
export const EDGE_RADIUS = 4;

export interface SimEdgeData extends Record<string, unknown> {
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
  data,
}: EdgeProps<SimFlowEdge>) {
  const value = useSimValue(data?.source ?? "");
  const hz = useSimHz(data?.source ?? "");
  const [path] = getSmoothStepPath({
    sourceX,
    sourceY,
    sourcePosition,
    targetX,
    targetY,
    targetPosition,
    borderRadius: EDGE_RADIUS,
  });
  const look = simEdgeLook(value === undefined ? undefined : { value, hz });
  return (
    <BaseEdge
      id={id}
      path={path}
      markerEnd={markerEnd}
      interactionWidth={interactionWidth}
      // A fast bool runs as a moving dash: at ~30 frames a second its flips would look like stutter.
      className={look.flow ? "sim-edge-flow" : undefined}
      style={{ ...style, strokeWidth: look.width, opacity: look.opacity }}
    />
  );
}
