import { For, Show } from "solid-js";
import { Handle, Position, type NodeProps } from "@dschz/solid-flow";
import type { ViewBlock, ViewPort } from "@crab/shared/api";
import { HEADER_H, inHandle, outHandle, ROW_H, signalColor } from "@crab/shared/logic/ports";
import type { BlockData } from "./flow";

/** Colour of a port: its signal colour, or the normal text colour for generic types. */
function portColor(p: ViewPort): string {
  return signalColor(p.ty) ?? "var(--md-on-surface)";
}

/** Connection point on the box edge; an inverted port is a hollow circle. */
function PortDot(props: { port: ViewPort; side: "in" | "out"; top: number }) {
  const isInput = props.side === "in";
  return (
    <Handle
      type={isInput ? "target" : "source"}
      position={isInput ? Position.Left : Position.Right}
      id={isInput ? inHandle(props.port.name) : outHandle(props.port.name)}
      style={{
        top: `${props.top}px`,
        ...(isInput ? { left: "-5px" } : { right: "-5px" }),
        width: "10px",
        height: "10px",
        "border-radius": "50%",
        ...(props.port.inverted
          ? { background: "var(--md-surface-container-high)", border: `1.5px solid ${portColor(props.port)}` }
          : { background: portColor(props.port), border: "none" }),
      }}
    />
  );
}

/** One row of ports: input on the left, output on the right, both with their handles. */
function PortRow(props: { block: ViewBlock; index: number }) {
  const top = () => HEADER_H + props.index * ROW_H + ROW_H / 2;
  const input = () => props.block.inputs[props.index];
  const output = () => props.block.outputs[props.index];
  return (
    <>
      <div
        class="absolute right-0 left-0 flex justify-between gap-2 px-2.5 text-[11px] leading-5"
        style={{ top: `${HEADER_H + props.index * ROW_H}px`, height: `${ROW_H}px` }}
      >
        <span class="truncate" style={{ color: input() ? portColor(input()!) : undefined }}>
          {input()?.label ?? ""}
        </span>
        <span class="truncate text-right" style={{ color: output() ? portColor(output()!) : undefined }}>
          {output()?.label ?? ""}
        </span>
      </div>
      <Show when={input()}>{(p) => <PortDot port={p()} side="in" top={top()} />}</Show>
      <Show when={output()}>{(p) => <PortDot port={p()} side="out" top={top()} />}</Show>
    </>
  );
}

/** Static look of a box block: title in the header, one row per port (CLAUDE.md, L8, L14, L15). */
export default function BlockNode(props: NodeProps<BlockData, "block">) {
  const rows = () => {
    const b = props.data.block;
    return Array.from({ length: Math.max(b.inputs.length, b.outputs.length) }, (_, i) => i);
  };
  return (
    <div class="relative h-full w-full">
      <Show when={(props.data.block.order ?? 0) > 0}>
        {/* Place in the scan (specs/canvas-rules); hidden by the toggle on the canvas. */}
        <span
          class="absolute -top-4 right-0 text-[10px] leading-4 text-muted-foreground in-[.hide-order]:hidden"
          title={props.data.block.task === "bg" ? "Порядок выполнения (фоновый лист)" : "Порядок выполнения"}
        >
          #{props.data.block.order}
          {props.data.block.task === "bg" ? " фон" : ""}
        </span>
      </Show>
      <div
        class={[
          "absolute inset-0 overflow-hidden rounded border bg-card text-card-foreground",
          { "border-primary outline-2 outline-primary": props.selected, "border-border": !props.selected },
        ]}
      >
        <div
          class="truncate px-1.5 text-xs leading-5 font-medium"
          style={{ height: `${HEADER_H}px` }}
          title={props.data.block.label}
        >
          {props.data.block.label}
        </div>
      </div>
      <For each={rows()}>{(i) => <PortRow block={props.data.block} index={i} />}</For>
    </div>
  );
}
