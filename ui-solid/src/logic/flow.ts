// Maps the logic view to solid-flow nodes and edges. Pure: no Solid or JSX imports.

import type { LogicView, RoutePoint, ViewBlock } from "@crab/shared/api";
import { inHandle, linkColor, outHandle } from "@crab/shared/logic/ports";
import type { Edge, Node } from "@dschz/solid-flow";

export interface BlockData extends Record<string, unknown> {
  block: ViewBlock;
}

export type BlockFlowNode = Node<BlockData, "block">;

/** What a link edge draws: its laid wire, or two labelled stubs when no wire fits. */
export interface RouteData extends Record<string, unknown> {
  points?: RoutePoint[];
  /** The wire ends on the trunk: a junction dot at its first point. */
  junction: boolean;
  broken: boolean;
  from: string;
  to: string;
}

/** Splits `block.port` at the first dot. */
export function splitRef(ref: string): [string, string] {
  const dot = ref.indexOf(".");
  return dot < 0 ? [ref, ""] : [ref.slice(0, dot), ref.slice(dot + 1)];
}

export function buildNodes(view: LogicView, sheet: number): BlockFlowNode[] {
  return view.blocks
    .filter((b) => b.sheet === sheet)
    .map((b) => ({
      id: b.id,
      type: "block",
      position: { x: b.x, y: b.y },
      width: b.w,
      height: b.h,
      data: { block: b },
    }));
}

export type RouteFlowEdge = Edge<RouteData, "route">;

export function buildEdges(view: LogicView, sheet: number): RouteFlowEdge[] {
  const onSheet = new Set(view.blocks.filter((b) => b.sheet === sheet).map((b) => b.id));
  const edges: RouteFlowEdge[] = [];
  for (const link of view.links) {
    const [fromBlock, fromPort] = splitRef(link.from);
    const [toBlock, toPort] = splitRef(link.to);
    if (!onSheet.has(fromBlock) || !onSheet.has(toBlock)) continue;
    const route = view.routes?.find((r) => r.from === link.from);
    const points = route?.branches.find((b) => b.to === link.to)?.points;
    const start = points?.[0];
    const data: RouteData = {
      points,
      junction: start !== undefined && (route?.junctions ?? []).some(([x, y]) => x === start[0] && y === start[1]),
      broken: route?.broken.includes(link.to) ?? false,
      from: link.from,
      to: link.to,
    };
    edges.push({
      // The target port is unique: one link per input.
      id: link.to,
      source: fromBlock,
      sourceHandle: outHandle(fromPort),
      target: toBlock,
      targetHandle: inHandle(toPort),
      type: "route",
      data,
      style: { stroke: linkColor(link.ty), "stroke-width": 1.5 },
    });
  }
  return edges;
}

/** The sheet shown: the smallest number among the blocks (1 when there are none). */
export function firstSheet(view: LogicView): number {
  return view.blocks.reduce((min, b) => Math.min(min, b.sheet), Number.POSITIVE_INFINITY) || 1;
}

/**
 * SVG path of a link. The laid wire is drawn while its ends sit on the ports (a branch starts on
 * the trunk, so only its input end is checked); a moved block gets a plain right-angle wire
 * through the middle until the drop lays it again.
 */
export function edgePath(
  points: RoutePoint[] | undefined,
  source: RoutePoint,
  target: RoutePoint,
  fromTrunk = false,
): string {
  const near = (p: RoutePoint | undefined, q: RoutePoint) =>
    p !== undefined && Math.abs(p[0] - q[0]) < 0.5 && Math.abs(p[1] - q[1]) < 0.5;
  if (points && near(points[points.length - 1], target) && (fromTrunk || near(points[0], source))) {
    return points.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x} ${y}`).join("");
  }
  const mid = Math.round((source[0] + target[0]) / 2);
  return `M${source[0]} ${source[1]}L${mid} ${source[1]}L${mid} ${target[1]}L${target[0]} ${target[1]}`;
}
