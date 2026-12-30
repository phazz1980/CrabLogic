import { Eye } from "lucide-react";
import { ObservedBlocksContext } from "@/logic/debugObservation";
import { useContext, useState, type CSSProperties } from "react";
import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import type { SimPort, ViewBlock, ViewPort } from "@crab/shared/api";
import { cn } from "@/lib/utils";
import { HEADER_H, inHandle, outHandle, portY, ROW_H, signalColor } from "@crab/shared/logic/ports";
import { PortMenuContext } from "@/logic/portMenuContext";
import { SimSetContext } from "@/logic/simContext";
import { formatSimLabel, normalizeSimNumber } from "@crab/shared/logic/simFormat";
import { GoToBlockContext, OpenPageContext, refLabel, SheetRefMenuContext, type SheetRef } from "@/logic/sheetRefs";
import { decodeZigbeeError } from "@/logic/zigbeeError";

export interface BlockNodeData extends Record<string, unknown> {
  block: ViewBlock;
  /** Simulation values of this block's ports, keyed by port name; absent when the simulation is off. */
  sim?: Record<string, SimPort>;
  /** Read-only live strings delivered to this block's connected inputs. */
  simInputs?: Record<string, SimPort>;
  /** Links of this block to blocks of other sheets. */
  refs?: SheetRef[];
}

const pageMark = (page: string) => (page === "web" ? "веб" : "экран");

/**
 * Marks of links to other sheets at one port: «→ 2» at an output, «1 →» at an input. A click opens
 * the other sheet with the block at the other end selected. A link to a widget of the web page or
 * of a screen looks like a variable block; a double click opens its constructor.
 */
function SheetRefMarks({
  blockId,
  refs,
  side,
  top,
  shift,
  color,
}: {
  /** Signal colour of the port: the wire to a widget mark. */
  color: string;
  blockId: string;
  refs: SheetRef[];
  side: "in" | "out";
  top: number;
  shift: number;
}) {
  const goTo = useContext(GoToBlockContext);
  const openPage = useContext(OpenPageContext);
  const refMenu = useContext(SheetRefMenuContext);
  const widget = refs.some((r) => r.page);
  const gap = widget ? 16 : 8;
  const position: CSSProperties =
    side === "out"
      ? { top: top - (widget ? 10 : 8), left: `calc(100% + ${gap + shift}px)` }
      : { top: top - (widget ? 10 : 8), right: `calc(100% + ${gap}px)` };
  return (
    <div className="absolute flex gap-0.5" style={position}>
      {widget && (
        <span
          className="pointer-events-none absolute top-1/2 h-px"
          style={{
            background: color,
            width: gap + shift,
            ...(side === "out" ? { right: "100%" } : { left: "100%" }),
          }}
        />
      )}
      {refs.map((r) => (
        <button
          key={`${r.peer}`}
          type="button"
          title={
            r.page
              ? `${r.page === "web" ? "Виджет веб-страницы" : "Виджет экрана"} ${r.peer} — двойной щелчок, чтобы открыть; правый щелчок — меню`
              : `Плата ${r.sheet}: ${r.peer} — щелчок, чтобы перейти; правый щелчок — меню`
          }
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            refMenu(e.clientX, e.clientY, blockId, r);
          }}
          className={cn(
            "nodrag nopan border whitespace-nowrap",
            r.page
              ? "h-5 rounded-[4px] border-(--md-outline) bg-(--md-secondary-container) px-2 text-xs font-medium text-(--md-on-secondary-container) hover:border-(--md-primary)"
              : "rounded border-(--md-primary) bg-(--md-surface-container-highest) px-1 text-[10px] leading-4 text-(--md-primary) hover:bg-(--md-primary-container)",
          )}
          onMouseDown={(e) => e.stopPropagation()}
          onDoubleClick={(e) => {
            e.stopPropagation();
            if (r.page) openPage(r.page, r.block);
          }}
          onKeyDown={(e) => {
            if (r.page && e.key === "Enter") openPage(r.page, r.block);
          }}
          onClick={(e) => {
            e.stopPropagation();
            if (!r.page) goTo(r.block);
          }}
        >
          {r.page ? `${pageMark(r.page)} · ${r.caption ?? r.block}` : refLabel(r)}
        </button>
      ))}
    </div>
  );
}

export type BlockFlowNode = Node<BlockNodeData, "block">;

/** Colour of a port: its signal colour, or the normal text colour for generic types. */
function portColor(p: ViewPort): string {
  return signalColor(p.ty) ?? "var(--md-on-surface)";
}

/** Handle of one port: a dot on the box edge; an inverted port is a hollow circle. */
function PortHandle({
  blockId,
  port,
  side,
  top,
}: {
  blockId: string;
  port: ViewPort;
  side: "in" | "out";
  top: number;
}) {
  const onPortMenu = useContext(PortMenuContext);
  const color = portColor(port);
  const isInput = side === "in";
  // Distinct magenta ring for inverted ports so they stand out from orange float and other signal colours.
  const style = port.inverted
    ? {
        background: "var(--background)",
        border: "2.5px solid #ec4899",
        boxShadow: "0 0 0 1px var(--background)",
      }
    : { background: color, border: "none" };
  return (
    <Handle
      type={isInput ? "target" : "source"}
      position={isInput ? Position.Left : Position.Right}
      id={isInput ? inHandle(port.name) : outHandle(port.name)}
      className={cn("!rounded-full", port.inverted ? "!h-3 !w-3" : "!h-2.5 !w-2.5")}
      // The port's own menu, not the block's.
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onPortMenu(e, blockId, port, side);
      }}
      style={{
        ...style,
        top,
        ...(isInput
          ? { left: port.inverted ? -6 : -5 }
          : { right: port.inverted ? -6 : -5 }),
      }}
    />
  );
}

/** Box block: header with the label, one row per port, constants on inputs, note below. */
function BoxBody({ block, selected }: { block: ViewBlock; selected: boolean }) {
  return (
    <div
      className={cn(
        "absolute inset-0 rounded-[4px] border bg-(--md-surface-container-high) text-(--md-on-surface)",
        selected ? "border-(--md-primary) outline-2 outline-(--md-primary)" : "border-(--md-outline)",
      )}
    >
      <div className="truncate px-1 text-xs leading-5 font-bold" style={{ height: HEADER_H }} title={block.label}>
        {block.label}
      </div>
      {Array.from({ length: Math.max(block.inputs.length, block.outputs.length) }, (_, i) => {
        const input = block.inputs[i];
        const output = block.outputs[i];
        return (
          <div
            key={i}
            className="absolute left-0 right-0 flex justify-between gap-1 px-1.5 text-[11px] leading-5"
            style={{ top: HEADER_H + i * ROW_H, height: ROW_H }}
          >
            <span className="truncate" style={{ color: input ? portColor(input) : undefined }}>
              {input?.label ?? ""}
            </span>
            <span className="truncate text-right" style={{ color: output ? portColor(output) : undefined }}>
              {output?.label ?? ""}
            </span>
          </div>
        );
      })}
    </div>
  );
}

/** Get/set block: a rounded tag with the variable name, ports on its side. */
function TagBody({ block, selected }: { block: ViewBlock; selected: boolean }) {
  const isSet = block.shape === "set";
  const variable = block.kind === "var_get" || block.kind === "var_set";
  const port = block.inputs[0] ?? block.outputs[0];
  return (
    <div
      className={cn(
        "absolute inset-0 flex items-center justify-center rounded-[4px] border px-1 text-xs font-medium whitespace-nowrap",
        "bg-(--md-secondary-container) text-(--md-on-secondary-container)",
        variable && "gap-1",
        isSet && block.inputs.length > 1 && "pl-5",
        selected ? "border-(--md-primary) outline-2 outline-(--md-primary)" : "border-(--md-outline)",
      )}
      style={{
        height: block.h,
        borderColor: variable && port ? signalColor(port.ty) : undefined,
        borderWidth: variable ? 2 : undefined,
      }}
    >
      {variable && (block.retained || block.write_on_change) && (
        <span className="flex shrink-0 items-center gap-0.5 leading-none [&_svg]:block">
          {block.retained && (
            <span role="img" aria-label="Сохранение во flash" title="Значение хранится во flash и восстанавливается после перезапуска">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" aria-hidden="true">
                <path d="M4 3h12l5 5v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Z" />
                <path d="M7 3v6h9V3M7 21v-8h10v8M13 5v2" />
              </svg>
            </span>
          )}
          {block.write_on_change && (
            <span role="img" aria-label="Запись только при изменении" title="Запись только при изменении входа">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" aria-hidden="true">
                <path d="M12 3 21 21H3Z" />
              </svg>
            </span>
          )}
        </span>
      )}
      <span className="min-w-0 truncate leading-4" title={block.label}>
        {block.label}
      </span>
      {isSet &&
        block.inputs.length > 1 &&
        block.inputs.map((p, i) => (
          <span
            key={p.name}
            className="absolute text-[9px] leading-none"
            style={{ left: 6, top: portY(block.shape, i, block.inputs.length, block.h) - 5 }}
          >
            {p.label}
          </span>
        ))}
    </div>
  );
}

/**
 * Value of an output while the simulation runs, above its link just right of the handle. A bool is 1/0 in the
 * signal colour when true; a hand-set one (`edit`) is clickable: a bool toggles, a number or text
 * opens a small input (Enter sets, Esc or blur cancels).
 */
function SimOutputLabel({
  blockId,
  blockKind,
  port,
  sim,
  top,
}: {
  blockId: string;
  blockKind: string;
  port: string;
  sim: SimPort;
  top: number;
}) {
  const onSimSet = useContext(SimSetContext);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [invalid, setInvalid] = useState(false);
  const key = `${blockId}.${port}`;
  const editable = sim.edit !== undefined;

  // Above the line that leaves the output, so the link does not cross the value.
  const position: CSSProperties = { top: top - 17, left: "calc(100% + 10px)" };

  if (editing) {
    return (
      <input
        autoFocus
        // Typing replaces the current value.
        onFocus={(e) => e.currentTarget.select()}
        aria-label={`Значение ${key}`}
        value={draft}
        onChange={(e) => {
          setDraft(e.target.value);
          setInvalid(false);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            setEditing(false);
          } else if (e.key === "Enter") {
            commit();
          }
        }}
        onBlur={() => setEditing(false)}
        onMouseDown={(e) => e.stopPropagation()}
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
        className={cn(
          "nodrag nopan absolute h-4 w-16 rounded border bg-(--md-surface-container-highest) px-1 text-[10px] text-(--md-on-surface) outline-none",
          invalid ? "border-destructive" : "border-(--md-primary)",
        )}
        style={position}
      />
    );
  }

  /** Sends the typed value; an unreadable number keeps the input open. */
  function commit() {
    if (sim.edit === "number") {
      const text = draft.trim().replace(",", ".");
      const n = Number(text);
      if (text === "" || !Number.isFinite(n)) {
        setInvalid(true);
        return;
      }
      onSimSet(key, normalizeSimNumber(n, sim));
    } else {
      onSimSet(key, draft);
    }
    setEditing(false);
  }

  function activate() {
    if (sim.edit === "bool") {
      onSimSet(key, !sim.value);
      return;
    }
    setDraft(String(sim.value));
    setInvalid(false);
    setEditing(true);
  }

  const isBool = typeof sim.value === "boolean";
  // A fast-flipping bool is shown as active: its value changes faster than the frames.
  const on = sim.value === true || sim.changing || sim.hz !== undefined;
  const zbError =
    blockKind === "zigbee_join" && port === "error" && typeof sim.value === "number"
      ? decodeZigbeeError(sim.value)
      : null;
  const hint =
    [zbError?.detail, sim.hint, sim.forced && "ПКМ — снять форсировку этого значения"]
      .filter(Boolean)
      .join(" · ") || undefined;
  const colour: CSSProperties | undefined = sim.forced
    ? { background: "#ffb74d", color: "#301700", borderColor: "#8a4200", outlineColor: "#8a4200" }
    : isBool && on ? { background: "var(--signal-bool)", color: "var(--md-surface)" } : undefined;

  return (
    <span
      className={cn(
        "absolute rounded border px-1 text-[10px] leading-3 whitespace-nowrap tabular-nums",
        // A true bool takes its colour from `colour`; a false one is muted; numbers and text read normally.
        isBool && on && "border-transparent",
        isBool &&
          !on &&
          "border-(--md-outline-variant) bg-(--md-surface-container-highest) text-(--md-on-surface-variant)",
        !isBool && !zbError && "border-(--md-outline-variant) bg-(--md-surface-container-highest) text-(--md-on-surface)",
        zbError && "border-destructive/60 bg-(--md-surface-container-highest) text-destructive",
        sim.forced && "ring-1 ring-(--md-warning)",
        editable
          ? "pointer-events-auto nodrag nopan cursor-pointer outline outline-1 outline-(--md-primary)"
          : hint
            ? "pointer-events-auto cursor-help"
            : "pointer-events-none",
      )}
      style={{ ...position, ...colour }}
      title={editable ? (hint ?? "Щелчок — задать значение") : hint}
      onMouseDown={editable ? (e) => e.stopPropagation() : undefined}
      onClick={
        editable
          ? (e) => {
              e.stopPropagation();
              activate();
            }
          : undefined
      }
      onDoubleClick={editable ? (e) => e.stopPropagation() : undefined}
      onContextMenu={sim.forced ? (e) => {
        e.preventDefault();
        e.stopPropagation();
        onSimSet(key, null);
      } : undefined}
    >
      {zbError
        ? `${sim.value} · ${zbError.short}`
        : typeof sim.value === "string" && sim.value === ""
          ? '""'
          : formatSimLabel(sim)}
      {sim.forced && <strong className="ml-1 border-l border-current/40 pl-1">F</strong>}
    </span>
  );
}

/** Custom node of the logic sheet: a block of the library at its layout position and size. */
export function BlockNode({ data, selected }: NodeProps<BlockFlowNode>) {
  const block = data.block;
  const observed = useContext(ObservedBlocksContext).has(block.id);
  const isBox = block.shape === "box";
  const count = (ports: ViewPort[]) => ports.length;

  return (
    <div className="relative" style={{ width: block.w, height: block.h }}>
      <div
        className="pointer-events-none absolute right-0 bottom-full left-0 truncate pb-0.5 text-[10px] leading-none text-(--md-on-surface-variant)"
        title={block.id}
      >
        {/* A widget card names its page; its caption is already inside a one-value card. */}
        {block.page
          ? pageMark(block.page) + (isBox ? ` · ${block.title || block.id}` : "")
          : block.title || block.id}
      </div>

      {isBox ? <BoxBody block={block} selected={selected} /> : <TagBody block={block} selected={selected} />}
      {observed && <span title="Блок в точечной отладке" className="pointer-events-none absolute -right-1 -top-3 z-10 rounded-[4px] bg-(--md-surface) p-0.5 text-(--md-primary)"><Eye size={12} /></span>}

      {block.inputs.map((p, i) => (
        <PortHandle
          blockId={block.id}
          key={`in-${p.name}`}
          port={p}
          side="in"
          top={portY(block.shape, i, count(block.inputs), block.h)}
        />
      ))}
      {block.outputs.map((p, i) => (
        <PortHandle
          blockId={block.id}
          key={`out-${p.name}`}
          port={p}
          side="out"
          top={portY(block.shape, i, count(block.outputs), block.h)}
        />
      ))}

      {block.inputs.map((p, i) =>
        (p.value ?? p.free) != null ? (
          <span
            key={`const-${p.name}`}
            // A default is pale and has no frame: it is not a constant the user set.
            className={cn(
              "pointer-events-none absolute rounded px-1 text-[10px] leading-4 whitespace-nowrap",
              p.value != null
                ? "border border-(--md-outline-variant) bg-(--md-surface-container-highest)"
                : "text-(--md-on-surface-variant) opacity-70",
            )}
            style={{
              top: portY(block.shape, i, count(block.inputs), block.h) - 8,
              right: "calc(100% + 8px)",
            }}
          >
            {p.value ?? p.free}
          </span>
        ) : null,
      )}

      {block.inputs.map((p, i) => {
        const sim = data.simInputs?.[p.name];
        if (!sim) return null;
        return (
          <span
            key={`sim-in-${p.name}`}
            className="pointer-events-none absolute rounded border border-(--md-outline-variant) bg-(--md-surface-container-highest) px-1 text-[10px] leading-3 whitespace-nowrap text-(--md-on-surface)"
            style={{ top: portY(block.shape, i, count(block.inputs), block.h) + 5, right: "calc(100% + 10px)" }}
          >
            {formatSimLabel(sim) || "«»"}
          </span>
        );
      })}
      {block.outputs.map((p, i) => {
        const sim = data.sim?.[p.name];
        if (!sim) return null;
        return (
          <SimOutputLabel
            key={`sim-${p.name}`}
            blockId={block.id}
            blockKind={block.kind}
            port={p.name}
            sim={sim}
            top={portY(block.shape, i, count(block.outputs), block.h)}
          />
        );
      })}

      {data.refs &&
        (["in", "out"] as const).flatMap((side) => {
          const ports = side === "in" ? block.inputs : block.outputs;
          return ports.map((p, i) => {
            const refs = data.refs!.filter((r) => r.side === side && r.port === p.name);
            if (refs.length === 0) return null;
            return (
              <SheetRefMarks
                key={`ref-${side}-${p.name}`}
                blockId={block.id}
                refs={refs}
                side={side}
                top={portY(block.shape, i, count(ports), block.h)}
                // Right of the simulation value of the output, when there is one.
                shift={side === "out" && data.sim?.[p.name] ? 54 : 0}
                color={portColor(p)}
              />
            );
          });
        })}

      {block.note && (
        <div
          className="pointer-events-none absolute left-0 whitespace-nowrap text-[10px] leading-none text-(--md-on-surface-variant)"
          style={{ top: block.h + 4 }}
        >
          {block.note}
        </div>
      )}
    </div>
  );
}
