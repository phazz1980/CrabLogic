import { createContext } from "react";
import type { LogicView, PortTy, ViewPort } from "@crab/shared/api";
import { isGenericTy } from "@crab/shared/logic/ports";

/**
 * A link that leaves the sheet: shown at the port as a small mark with the other sheet's number;
 * a click on it opens that sheet and selects the block at the other end.
 */
export interface SheetRef {
  /** The port of this block the link starts or ends at. */
  port: string;
  side: "in" | "out";
  /** The sheet and the `block.port` at the other end. */
  sheet: number;
  block: string;
  peer: string;
  /** The other end is a widget of the web page or of a screen (no sheet): its view and caption. */
  page?: "web" | "screens";
  caption?: string;
}

function splitRef(ref: string): [string, string] {
  const dot = ref.indexOf(".");
  return dot < 0 ? [ref, ""] : [ref.slice(0, dot), ref.slice(dot + 1)];
}

/** The links between blocks of different sheets, by block id, for both ends. */
export function crossSheetRefs(view: LogicView): Map<string, SheetRef[]> {
  const sheetOf = new Map(view.blocks.map((b) => [b.id, b.sheet]));
  const refs = new Map<string, SheetRef[]>();
  const push = (id: string, ref: SheetRef) => {
    const list = refs.get(id);
    if (list) list.push(ref);
    else refs.set(id, [ref]);
  };
  for (const link of view.links) {
    const [fromBlock, fromPort] = splitRef(link.from);
    const [toBlock, toPort] = splitRef(link.to);
    const fromSheet = sheetOf.get(fromBlock);
    const toSheet = sheetOf.get(toBlock);
    if (fromSheet === undefined || toSheet === undefined || fromSheet === toSheet) continue;
    push(fromBlock, { port: fromPort, side: "out", sheet: toSheet, block: toBlock, peer: link.to });
    push(toBlock, { port: toPort, side: "in", sheet: fromSheet, block: fromBlock, peer: link.from });
  }
  for (const r of view.page_refs ?? []) {
    push(r.block, {
      port: r.port,
      side: r.side,
      sheet: 0,
      block: r.widget,
      peer: r.peer,
      page: r.page,
      caption: r.caption,
    });
  }
  return refs;
}

/** Caption of a mark: «→ 2» / «1 →» to a sheet, «→ Веб: Давление» / «Веб: Насос →» to a widget. */
export function refLabel(ref: SheetRef): string {
  const to = ref.page ? `${ref.page === "web" ? "Веб" : "Экран"}: ${ref.caption ?? ref.block}` : String(ref.sheet);
  return ref.side === "out" ? `→ ${to}` : `${to} →`;
}

/** Opens the view of a page widget (`web`, `screens`); provided by the canvas. */
export const OpenPageContext = createContext<(page: "web" | "screens", widget?: string) => void>(() => {});

/** A port on another sheet that the chosen port can be linked to. */
export interface LinkCandidate {
  sheet: number;
  block: string;
  /** `block.port` at the other end. */
  ref: string;
  label: string;
  ty: PortTy;
  /** For an input: the output already linked to it (the new link replaces it). */
  linked?: string;
}

/** Same rule as the check of `connect`: a generic port matches any type, others must be equal. */
function fits(a: PortTy, b: PortTy): boolean {
  return isGenericTy(a) || isGenericTy(b) || a === b;
}

/**
 * Ports of blocks on other sheets that fit `block.port`: inputs for an output, outputs for an input;
 * ordered by sheet, then as the blocks stand in the view.
 */
export function linkCandidates(view: LogicView, block: string, port: ViewPort, side: "in" | "out"): LinkCandidate[] {
  const own = view.blocks.find((b) => b.id === block);
  if (!own) return [];
  const linkTo = new Map(view.links.map((l) => [l.to, l.from]));
  const out: LinkCandidate[] = [];
  for (const b of view.blocks) {
    if (b.sheet === own.sheet) continue;
    const ports = side === "out" ? b.inputs : b.outputs;
    for (const p of ports) {
      if (!fits(port.ty, p.ty)) continue;
      const ref = `${b.id}.${p.name}`;
      out.push({
        sheet: b.sheet,
        block: b.id,
        ref,
        label: p.label || p.name,
        ty: p.ty,
        linked: side === "out" ? linkTo.get(ref) : undefined,
      });
    }
  }
  return out.sort((a, b) => a.sheet - b.sheet);
}

/** The input end (`block.port`) of a cross-sheet link seen from `block`: what `disconnect` takes. */
export function refInput(block: string, ref: SheetRef): string {
  return ref.side === "out" ? ref.peer : `${block}.${ref.port}`;
}

/** Right click on a cross-sheet mark: the canvas shows its menu (go there, delete the link). */
export const SheetRefMenuContext = createContext<(x: number, y: number, block: string, ref: SheetRef) => void>(
  () => {},
);

/** Opens the sheet of a block and selects it; provided by the canvas (kept here for hot reload). */
export const GoToBlockContext = createContext<(block: string) => void>(() => {});
