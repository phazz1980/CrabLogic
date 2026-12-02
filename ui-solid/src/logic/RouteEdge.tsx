import { Show } from "solid-js";
import { BaseEdge, type EdgeProps } from "@dschz/solid-flow";
import { edgePath, type RouteData } from "./flow";

/** Length of a stub of a link with no wire, px. */
const STUB = 24;

/**
 * A link: its wire laid by `crab-layout` (right angles only), a dot where it leaves the trunk,
 * or two labelled stubs when no wire keeps the clearances (specs/canvas-rules).
 */
export default function RouteEdge(props: EdgeProps<RouteData, "route">) {
  const color = () => (props.style?.stroke as string | undefined) ?? "currentColor";
  const path = () =>
    edgePath(props.data?.points, [props.sourceX, props.sourceY], [props.targetX, props.targetY], props.data?.junction);
  return (
    <Show
      when={!props.data?.broken}
      fallback={
        <>
          <BaseEdge
            path={`M${props.sourceX} ${props.sourceY}h${STUB}M${props.targetX - STUB} ${props.targetY}h${STUB}`}
            style={props.style}
            interactionWidth={12}
          />
          <text x={props.sourceX + STUB + 3} y={props.sourceY + 3} font-size="10" fill={color()}>
            → {props.data?.to}
          </text>
          <text x={props.targetX - STUB - 3} y={props.targetY + 3} font-size="10" fill={color()} text-anchor="end">
            {props.data?.from} →
          </text>
        </>
      }
    >
      <BaseEdge path={path()} style={props.style} interactionWidth={12} />
      <Show when={props.data?.junction && props.data.points?.[0]}>
        {(p) => <circle cx={p()[0]} cy={p()[1]} r={3} fill={color()} />}
      </Show>
    </Show>
  );
}
