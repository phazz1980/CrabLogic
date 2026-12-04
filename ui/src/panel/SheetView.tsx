import {
  createElement,
  useEffect,
  useRef,
  useState,
  type DragEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Maximize2, Minus, Plus } from "lucide-react";
import * as api from "@crab/shared/api";
import type { PageSize, PanelHit, PanelLayoutEdit, PanelSheet, SheetItem } from "@crab/shared/api";
import { ContextMenu, type MenuItem } from "@/components/ContextMenu";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { deleteSelection, textPlace } from "@crab/shared/panel/actions";
import { TEXT_PALETTE_ID } from "@/panel/PanelPalette";
import {
  PALETTE_DRAG_TYPE,
  deltaMm,
  hitTolerance,
  frameStarts,
  isDragHit,
  busKey,
  moveEdit,
  onTerminal,
  portRef,
  toMm,
  type Point,
} from "@crab/shared/panel/geometry";
import { followedWires } from "@crab/shared/panel/followWires";
import { copyTargets } from "@crab/shared/panel/clipboard";
import { hitTest, opToSvg } from "@crab/shared/panel/ops";
import { supplyActions } from "@crab/shared/panel/supplyEdit";
import {
  itemInGroup,
  itemIsSelected,
  selectionOfHit,
  selectionOfItem,
  mergeGroups,
  nudgeKeys,
  ownerOf,
  toggleInGroup,
  type PanelGroup,
  type PanelSelection,
} from "@crab/shared/panel/selection";

/** Paper margin shown around the page, where the shadow lies. */
const MARGIN = 40;
/** A free text, a designation or a contact table: what Shift takes and moves. */
function isShiftHit(hit: PanelHit): boolean {
  return (
    hit.what === "text" ||
    hit.what === "label" ||
    (hit.what === "symbol" && hit.device.endsWith("/table"))
  );
}

/**
 * What a hit of the sheet may be, as the Shift key says: with Shift held only a free text, a
 * designation or a contact table is taken; without it none of them is.
 */
function allowedHit(hit: PanelHit | null, shift: boolean): PanelHit | null {
  if (!hit) return null;
  return isShiftHit(hit) === shift ? hit : null;
}

/** Screen pixels a pointer may move before a press counts as a drag. */
const DRAG_SLOP = 3;
/** Screen pixels around the pointer that a hit still counts. */
const HIT_PIXELS = 6;
const ZOOM_STEP = 1.1;

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** The device part of a label key `label:<part>:<tag>`; the part may contain `/`. */
function labelPart(key: string): string | null {
  const start = "label:".length;
  const end = key.indexOf(":", start);
  return end < 0 ? null : key.slice(start, end);
}

function fitBox(page: PageSize): Box {
  return { x: -MARGIN, y: -MARGIN, w: page.w + 2 * MARGIN, h: page.h + 2 * MARGIN };
}

/** Zooms by `factor` keeping the point `p` (in sheet units) where it is on the screen. */
function zoomAround(view: Box, p: Point, factor: number, page: PageSize): Box {
  const minW = 60;
  const maxW = page.w * 6;
  const w = Math.min(maxW, Math.max(minW, view.w * factor));
  const ratio = w / view.w;
  return {
    x: p.x - (p.x - view.x) * ratio,
    y: p.y - (p.y - view.y) * ratio,
    w,
    h: view.h * ratio,
  };
}

/** A press in progress. `mode` is decided once the pointer moved and the hit is known. */
interface Gesture {
  button: number;
  /** Press point: screen and page units. */
  press: { x: number; y: number };
  start: Point;
  /** Latest pointer position: screen and page units. */
  last: { x: number; y: number };
  cur: Point;
  view: Box;
  /** Screen pixels per page unit at the press. */
  scale: number;
  /** What is under the press; undefined while `panel_hit` runs. */
  hit: PanelHit | null | undefined;
  moved: boolean;
  mode: "pan" | "drag" | "port" | "frame" | "none" | null;
  /** A hover probe of a port is in flight. */
  probing: boolean;
  /** Ctrl (or Cmd) was held at the press: the pick joins the group instead of replacing the selection. */
  ctrl: boolean;
  /** Shift was held at the press: only then a text, a designation or a contact table is moved. */
  shift: boolean;
  /** Shift was held and an element was under the press: it is neither moved nor panned over. */
  blocked: boolean;
}

interface Ghost {
  key: string;
  /** The keys of a group dragged together; `key` alone when only one item moves. */
  keys?: string[];
  dx: number;
  dy: number;
}

interface TextAt {
  /** Where the text goes, in page units. */
  at: Point;
  /** Where the input stands, in pixels of the view. */
  left: number;
  top: number;
}

interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
}

/** A pending question of the sheet number of a supply line. */
interface SheetAsk {
  title: string;
  min: number;
  max: number;
  initial: number;
  onSubmit: (to: number) => void;
}

/** Small window asking a whole sheet number within `min`..`max`; «Применить» sends it. */
function SheetNumberDialog({
  title,
  min,
  max,
  initial,
  onSubmit,
  onClose,
}: SheetAsk & { onClose: () => void }) {
  const [text, setText] = useState(String(initial));
  const n = Number(text);
  const valid = Number.isInteger(n) && n >= min && n <= max;
  const submit = () => {
    if (!valid) return;
    onSubmit(n);
    onClose();
  };
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <Card role="dialog" aria-modal="true" className="w-full max-w-xs">
        <CardHeader className="px-4 pb-2 pt-3">
          <CardTitle className="text-sm">{title}</CardTitle>
        </CardHeader>
        <CardContent className="px-4 pb-2 pt-0">
          <label className="flex items-center gap-2 text-xs">
            Номер листа
            <input
              type="number"
              min={min}
              max={max}
              autoFocus
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") submit();
              }}
              className="h-7 w-20 rounded-md border border-input bg-background px-2 text-xs text-foreground"
            />
          </label>
          <p className="mt-1 text-[11px] text-muted-foreground">от {min} до {max}</p>
        </CardContent>
        <div className="flex justify-end gap-2 px-4 pb-3">
          <Button type="button" size="sm" variant="outline" onClick={onClose}>
            Отмена
          </Button>
          <Button type="button" size="sm" disabled={!valid} onClick={submit}>
            Применить
          </Button>
        </div>
      </Card>
    </div>
  );
}

export interface SheetViewProps {
  sheet: PanelSheet;
  /** Sheet id for new texts (`power:0`); null where texts cannot be added (title, tables). */
  sheetId: string | null;
  selection: PanelSelection;
  onSelect: (sel: PanelSelection) => void;
  /** The group of the last frame (right-button drag), or null. */
  group: PanelGroup | null;
  onGroup: (group: PanelGroup | null) => void;
  /** After an edit: the selection to show next; undefined keeps the current one. */
  onEdited: (next?: PanelSelection) => void;
  onError: (e: unknown) => void;
  /** Whether the clipboard holds devices: «Вставить» on empty paper is offered then. */
  canPaste: boolean;
  /** «Копировать» on a device: the device ids of the copy (the group's when it is in a group). */
  onCopy: (ids: string[]) => void;
  onPaste: () => void;
  /** A click on a reference opens its sheet. */
  onOpenSheet: (ref: string) => void;
  /** A double click on an element opens its settings window. */
  onOpenSettings: (sel: PanelSelection) => void;
}

/** One sheet of the panel as SVG: pan, zoom, select, drag, link terminals, drop, texts. */
export function SheetView({
  sheet,
  sheetId,
  selection,
  onSelect,
  group,
  onGroup,
  onEdited,
  onError,
  canPaste,
  onCopy,
  onPaste,
  onOpenSheet,
  onOpenSettings,
}: SheetViewProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const [view, setView] = useState<Box>(() => fitBox(sheet.page));
  const [hovered, setHovered] = useState<number | null>(null);
  const [ghost, setGhost] = useState<Ghost | null>(null);
  useEffect(() => setGhost(null), [sheet]);
  // Where a dragged break point of a wire stands while the press is held, in page units.
  const [pointAt, setPointAt] = useState<Point | null>(null);
  // The lines of a supply line as they will be after the drag, by operation index: shown while it
  // is held, the sheet's own lines of it are hidden meanwhile.
  const [wirePreview, setWirePreview] = useState<Record<number, PanelSheet["ops"][number]> | null>(null);
  // A dropped drag keeps its preview until the redrawn sheet arrives, like the ghost above.
  useEffect(() => setWirePreview(null), [sheet]);
  const [rubber, setRubber] = useState<{ from: Point; to: Point } | null>(null);
  // The group frame drawn by a right-button drag.
  const [frame, setFrame] = useState<{ from: Point; to: Point } | null>(null);
  // What is under the pointer while a wire is dragged from a terminal: a port or a supply line.
  const [dropTarget, setDropTarget] = useState<PanelHit | null>(null);
  // The terminal under the pointer when nothing is pressed: a wire can be drawn from it.
  const [hoverPort, setHoverPort] = useState<Point | null>(null);
  const hoverProbing = useRef(false);
  const [textAt, setTextAt] = useState<TextAt | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [ask, setAsk] = useState<SheetAsk | null>(null);
  const dragRef = useRef<Gesture | null>(null);

  // A new sheet is shown whole.
  useEffect(() => {
    setView(fitBox(sheet.page));
    setHovered(null);
    setHoverPort(null);
    setTextAt(null);
  }, [sheet.index, sheet.page.w, sheet.page.h]);

  // Pressing or releasing Shift drops the hover outline: with Shift only texts are outlined, and
  // the next pointer move sets the outline again.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Shift" && !e.repeat) setHovered(null);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKey);
    };
  }, []);

  /** Page units under a screen point, from the current transform of the SVG. */
  const toUnitsAt = (clientX: number, clientY: number): Point | null => {
    const svg = svgRef.current;
    const ctm = svg?.getScreenCTM();
    if (!svg || !ctm) return null;
    const pt = svg.createSVGPoint();
    pt.x = clientX;
    pt.y = clientY;
    const p = pt.matrixTransform(ctm.inverse());
    return { x: p.x, y: p.y };
  };

  const screenPerUnit = (): number => svgRef.current?.getScreenCTM()?.a ?? 1;

  // The item under the pointer, for the hover outline. A free text is outlined only with Shift held:
  // without it the outline would sit in the way of moving the elements under it.
  const localItemAt = (clientX: number, clientY: number, shift: boolean): number | null => {
    const p = toUnitsAt(clientX, clientY);
    if (shift) {
      // Only texts count with Shift: free texts first, then a contact table whole (its own texts
      // must not take it apart), then designations.
      if (!p) return null;
      for (const keep of [
        (it: (typeof sheet.items)[number]) => it.kind === "label" && !!it.key?.startsWith("text:"),
        (it: (typeof sheet.items)[number]) => !!it.device?.endsWith("/table"),
        (it: (typeof sheet.items)[number]) => it.kind === "label",
      ]) {
        const texts = sheet.items.filter(keep);
        const found = hitTest(texts, p.x, p.y);
        if (found === null) continue;
        // A text of a contact table (`label:K1/table:…`) outlines the whole table.
        const owner = texts[found].key?.match(/^label:([^:]*\/table):/)?.[1];
        const table = owner ? sheet.items.findIndex((it) => it.device === owner) : -1;
        return table >= 0 ? table : sheet.items.indexOf(texts[found]);
      }
      return null;
    }
    const i = p ? hitTest(sheet.items, p.x, p.y) : null;
    if (i === null) return null;
    const item = sheet.items[i];
    // Labels (designations) are outlined and taken like texts: not without Shift, as in allowedHit.
    if (item.kind === "label") return null;
    // A contact table is moved with Shift only, as in the editor.
    if (item.device?.endsWith("/table")) return null;
    return i;
  };

  // Wheel zooms around the cursor; a native listener, so the page does not scroll.
  useEffect(() => {
    const el = svgRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const ctm = el.getScreenCTM();
      if (!ctm) return;
      const pt = el.createSVGPoint();
      pt.x = e.clientX;
      pt.y = e.clientY;
      const p = pt.matrixTransform(ctm.inverse());
      const factor = e.deltaY < 0 ? 1 / ZOOM_STEP : ZOOM_STEP;
      setView((v) => zoomAround(v, { x: p.x, y: p.y }, factor, sheet.page));
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [sheet.page]);

  const zoomByButton = (factor: number) => {
    setView((v) => zoomAround(v, { x: v.x + v.w / 2, y: v.y + v.h / 2 }, factor, sheet.page));
  };

  /** Applies the pointer position to a press: decides the mode, pans, shows drag and link previews. */
  const update = (g: Gesture, clientX: number, clientY: number) => {
    g.last = { x: clientX, y: clientY };
    const dx = clientX - g.press.x;
    const dy = clientY - g.press.y;
    if (!g.moved && Math.hypot(dx, dy) > DRAG_SLOP) g.moved = true;
    const cur = toUnitsAt(clientX, clientY);
    if (cur) g.cur = cur;
    const hit = g.hit;
    if (g.moved && g.mode === null && hit !== undefined) {
      if (g.button === 1) g.mode = "pan";
      else if (frameStarts(g.button, hit === null, g.blocked)) g.mode = "frame";
      else if (hit === null) g.mode = "none";
      else if (hit.what === "port") g.mode = "port";
      else if (isDragHit(hit)) g.mode = "drag";
      else g.mode = "none";
    }
    if (!g.moved) return;
    if (g.mode === "frame") {
      setFrame({ from: g.start, to: g.cur });
      return;
    }
    if (g.mode === "pan") {
      setView({ ...g.view, x: g.view.x - dx / g.scale, y: g.view.y - dy / g.scale });
    } else if (g.mode === "drag" && hit && (hit.what === "symbol" || hit.what === "label")) {
      const dx = g.cur.x - g.start.x;
      const dy = g.cur.y - g.start.y;
      const dragKeys = groupDragKeys(hit);
      if (hit.what === "label") {
        setGhost({ key: hit.key, keys: dragKeys, dx, dy });
      } else {
        // The labels of the dragged devices move with them, and so do the wires that end on them.
        const base = dragKeys ?? [hit.key];
        // The contact table under a coil goes with the coil (its own drag moves the table alone).
        const owners = new Set(
          sheet.items.flatMap((item) => (item.kind === "symbol" && item.key && base.includes(item.key) && item.device && !item.device.endsWith("/table") ? [`${ownerOf(item.device)}/table`] : [])),
        );
        const tables = sheet.items.flatMap((item) =>
          item.kind === "symbol" && item.key && item.device && owners.has(item.device) ? [item.key] : [],
        );
        const keys = [...base, ...tables];
        const devices = new Set(
          sheet.items.flatMap((item) => (item.kind === "symbol" && item.key && keys.includes(item.key) && item.device ? [item.device, ownerOf(item.device)] : [])),
        );
        const labels = sheet.items.flatMap((item) => {
          const part = item.kind === "label" && item.key ? labelPart(item.key) : null;
          return part !== null && devices.has(part) && item.key ? [item.key] : [];
        });
        setGhost({ key: hit.key, keys: [...new Set([...keys, ...labels])], dx, dy });
        // Wires follow the dragged symbols; the table's wires stay on the contact rows.
        const moved = sheet.items.flatMap((item) =>
          item.kind === "symbol" && item.key && base.includes(item.key) ? [item.bbox] : [],
        );
        if (moved.length > 0) setWirePreview(followedWires(sheet.items, sheet.ops, moved, dx, dy));
      }
    } else if (g.mode === "drag" && hit && hit.what === "bus") {
      // A supply line moves up and down only: its horizontal moves to the pointer's height, its
      // vertical parts keep their far end, and the wires that hang on it follow.
      const bus = sheet.items.find((item) => item.kind === "bus" && item.key === hit.key);
      if (bus) setWirePreview(dragLine(bus, sheet, "h", g.start, g.cur));
    } else if (g.mode === "drag" && hit && hit.what === "line_row") {
      // The risers move sideways, the rows and the turn up and down; the wires that end on the
      // line follow it, as they follow a dragged device.
      const row = sheet.items.find((item) => item.kind === "line_row" && item.device === hit.device);
      if (row) setWirePreview(dragLine(row, sheet, hit.key.startsWith("run:") ? "v" : "h", g.start, g.cur));
    } else if (g.mode === "drag" && hit && hit.what === "point") {
      setPointAt(g.cur);
    } else if (g.mode === "drag" && hit && hit.what === "text") {
      // A free text is an item of the sheet under the key `text:<id>`, so it moves like a label.
      setGhost({ key: `text:${hit.id}`, dx: g.cur.x - g.start.x, dy: g.cur.y - g.start.y });
    } else if (g.mode === "port" && hit && hit.what === "port") {
      setRubber({ from: { x: hit.x, y: hit.y }, to: g.cur });
      if (!g.probing) {
        g.probing = true;
        const tol = hitTolerance(HIT_PIXELS, screenPerUnit());
        api
          .panelHit(sheet.index, g.cur.x, g.cur.y, tol, g.shift)
          .then((h) => {
            g.probing = false;
            if (dragRef.current === g) setDropTarget(h);
          })
          .catch(() => {
            g.probing = false;
          });
      }
    }
  };

  /** The keys of the group a dragged symbol belongs to (the symbol itself is one of them); none otherwise. */
  const groupDragKeys = (hit: PanelHit): string[] | undefined => {
    if (!group || hit.what !== "symbol" || hit.device.endsWith("/table")) return undefined;
    if (!group.devices.includes(ownerOf(hit.device))) return undefined;
    const keys = nudgeKeys(sheet.items, null, group);
    return keys.length > 1 ? keys : undefined;
  };

  const onPointerDown = (e: ReactPointerEvent<SVGSVGElement>) => {
    if (e.button !== 0 && e.button !== 1) return;
    const start = toUnitsAt(e.clientX, e.clientY);
    if (!start) return;
    setTextAt(null);
    const g: Gesture = {
      button: e.button,
      press: { x: e.clientX, y: e.clientY },
      start,
      last: { x: e.clientX, y: e.clientY },
      cur: start,
      view,
      scale: screenPerUnit(),
      hit: e.button === 1 ? null : undefined,
      moved: false,
      mode: e.button === 1 ? "pan" : null,
      probing: false,
      shift: e.shiftKey,
      ctrl: e.ctrlKey || e.metaKey,
      blocked: false,
    };
    dragRef.current = g;
    e.currentTarget.setPointerCapture(e.pointerId);
    if (e.button === 0) {
      const tol = hitTolerance(HIT_PIXELS, g.scale);
      api.panelHit(sheet.index, start.x, start.y, tol, e.shiftKey).then(
        (h) => {
          if (dragRef.current !== g) return;
          // A free text takes a press only with Shift; without it the press meets what is under it.
          // A free text or a label of an element takes a press only with Shift (as in the editor).
          g.hit = allowedHit(h ?? null, g.shift);
          g.blocked = g.shift && g.hit === null && !!h;
          update(g, g.last.x, g.last.y);
        },
        () => {
          if (dragRef.current !== g) return;
          g.hit = null;
          update(g, g.last.x, g.last.y);
        },
      );
    }
  };

  /** Marks the terminal a wire can be drawn from while the pointer is over it (one request at a time). */
  const probeHoverPort = (clientX: number, clientY: number, shift: boolean) => {
    const p = toUnitsAt(clientX, clientY);
    if (!p || hoverProbing.current) return;
    hoverProbing.current = true;
    api
      .panelHit(sheet.index, p.x, p.y, hitTolerance(HIT_PIXELS, screenPerUnit()), shift)
      .then(
        (h) => setHoverPort(h?.what === "port" ? { x: h.x, y: h.y } : null),
        () => setHoverPort(null),
      )
      .finally(() => {
        hoverProbing.current = false;
      });
  };

  const onPointerMove = (e: ReactPointerEvent<SVGSVGElement>) => {
    const g = dragRef.current;
    if (!g) {
      setHovered(localItemAt(e.clientX, e.clientY, e.shiftKey));
      probeHoverPort(e.clientX, e.clientY, e.shiftKey);
      return;
    }
    update(g, e.clientX, e.clientY);
  };

  /** A click picks `sel`; with Ctrl a device or a wire joins the group (or leaves it). */
  const pick = (g: Gesture, sel: PanelSelection) => {
    const grouped = g.ctrl ? toggleInGroup(selection, group, sel) : null;
    if (g.ctrl && (sel?.kind === "device" || sel?.kind === "wire")) onGroup(grouped);
    else onSelect(sel);
  };

  /** A press without a move: select what is under it, or nothing; a reference opens its sheet. */
  const click = (g: Gesture, clientX: number, clientY: number) => {
    const hit = g.hit;
    if (hit === undefined) {
      const i = localItemAt(clientX, clientY, g.shift);
      const item = i === null ? undefined : sheet.items[i];
      pick(g, item ? selectionOfItem(item) : null);
      return;
    }
    if (hit?.what === "ref") {
      onOpenSheet(hit.sheet);
      return;
    }
    pick(g, selectionOfHit(hit));
  };

  /** Commits a drag on release: one layout edit, a text move, or a link between terminals. */
  const finishDrag = async (g: Gesture, hit: PanelHit) => {
    if (g.mode === "drag") {
      switch (hit.what) {
        case "symbol":
        case "label": {
          // A symbol of the group takes the whole group along, in one undo step.
          const keys = groupDragKeys(hit);
          const moved = keys && moveEdit(hit.key, g.start, g.cur);
          if (keys && moved?.kind === "move") {
            await api.panelLayoutEdit({ kind: "move_many", keys, dx: moved.dx, dy: moved.dy });
            onEdited();
            return;
          }
          const edit = moveEdit(hit.key, g.start, g.cur);
          if (!edit) return;
          await api.panelLayoutEdit(edit);
          onEdited(selectionOfHit(hit));
          return;
        }
        case "bus": {
          // A supply line (`bus:<sheet>:<line>`) moves up and down; its layout offset is `dy`.
          const dy = Math.round(g.cur.y - g.start.y);
          if (dy === 0) return;
          await api.panelLayoutEdit({ kind: "move", key: hit.key, dx: 0, dy });
          onEdited(undefined);
          return;
        }
        case "line_row": {
          // The rows, the turn and the riser of a supply line move by their keys; the backend
          // keeps the axis each key moves along.
          const edit = moveEdit(hit.key, g.start, g.cur);
          if (!edit) return;
          await api.panelLayoutEdit(edit);
          onEdited(undefined);
          return;
        }
        case "point":
          await api.panelLayoutEdit({ kind: "move_point", key: hit.key, point: hit.index, x: g.cur.x, y: g.cur.y });
          onEdited(selectionOfHit(hit));
          return;
        case "text": {
          const { dx, dy } = deltaMm(g.start, g.cur);
          if (dx === 0 && dy === 0) return;
          const place = await textPlace(hit.id);
          await api.runCommand("set_panel_text", {
            text_id: hit.id,
            x_mm: place.x_mm + dx,
            y_mm: place.y_mm + dy,
          });
          onEdited(selectionOfHit(hit));
          return;
        }
        default:
          return;
      }
    }
    if (g.mode === "port" && hit.what === "port") {
      const tol = hitTolerance(HIT_PIXELS, screenPerUnit());
      if (onTerminal(hit, g.cur, tol)) return;
      // The command decides what the release point means: a terminal, a supply line or nothing.
      await api.panelConnect(sheet.index, portRef(hit.device, hit.port), g.cur.x, g.cur.y, tol);
      onEdited({ kind: "device", id: hit.device });
    }
  };

  /** A frame released: the devices and wires inside it become the group (none clears it). */
  const selectInFrame = async (from: Point, to: Point, merge: boolean) => {
    const res = await api.panelGroup(sheet.index, from.x, from.y, to.x, to.y);
    const found = merge ? mergeGroups(selection, group, res) : res;
    onGroup(found.devices.length > 0 || found.wires.length > 0 ? found : null);
  };

  const onPointerUp = (e: ReactPointerEvent<SVGSVGElement>) => {
    const g = dragRef.current;
    dragRef.current = null;
    // A dropped device keeps its ghost until the redrawn sheet arrives (see the effect on `sheet`).
    if (!(g?.mode === "drag" && g.moved)) setGhost(null);
    setPointAt(null);
    if (!(g?.mode === "drag" && g.moved)) setWirePreview(null);
    setRubber(null);
    setFrame(null);
    setDropTarget(null);
    if (!g) return;
    if (g.mode === "frame") {
      selectInFrame(g.start, toUnitsAt(e.clientX, e.clientY) ?? g.cur, g.ctrl).catch(onError);
      return;
    }
    if (!g.moved) {
      if (g.button === 0) click(g, e.clientX, e.clientY);
      return;
    }
    if (g.hit) {
      finishDrag(g, g.hit).catch(onError);
    }
  };

  const reset = (key: string) => {
    api.panelLayoutEdit({ kind: "reset", key }).then(() => onEdited(), onError);
  };

  const removeSelected = (sel: PanelSelection) => {
    deleteSelection(sel).then((done) => {
      if (done) onEdited(null);
    }, onError);
  };

  const runLayoutEdit = (edit: PanelLayoutEdit) => {
    api.panelLayoutEdit(edit).then(() => onEdited(), onError);
  };

  /** Asks the sheet number of a supply line: the sheets from the next one to the sheet count plus 8. */
  const askSheet = (title: string, initial: number, onSubmit: (to: number) => void) => {
    api.panelSheets().then((info) => {
      const min = sheet.index + 2;
      setAsk({ title, min, max: info.sheets.length + 8, initial: Math.max(min, initial), onSubmit });
    }, onError);
  };

  const supplyItems = (hit: PanelHit): MenuItem[] =>
    supplyActions(hit).map((a) => ({
      label: a.label,
      onSelect: a.ask
        ? () => askSheet(a.label, hit.what === "bus_end" ? hit.to : sheet.index + 2, (to) => runLayoutEdit(a.edit(to)))
        : () => runLayoutEdit(a.edit(null)),
    }));

  const menuItems = (hit: PanelHit): MenuItem[] => {
    switch (hit.what) {
      case "symbol": {
        // A device of the group copies the whole group, as Ctrl+C does.
        const inGroup = group?.devices.includes(ownerOf(hit.device)) ? group : null;
        return [
          { label: "Копировать", onSelect: () => onCopy(copyTargets({ kind: "device", id: ownerOf(hit.device) }, inGroup)) },
          { label: "Вернуть на место", onSelect: () => reset(hit.key) },
          {
            label: "Удалить",
            danger: true,
            onSelect: () => removeSelected({ kind: "device", id: hit.device }),
          },
        ];
      }
      case "label":
        return [{ label: "Вернуть на место", onSelect: () => reset(hit.key) }];
      case "bus":
        return [
          { label: "Вернуть на место", onSelect: () => reset(hit.key) },
          ...(hit.what === "bus" && hit.key
            ? [
                {
                  label: "Вернуть линию на место",
                  onSelect: () => reset(hit.key),
                },
              ]
            : []),
          ...supplyItems(hit),
        ];
      case "bus_end":
      case "line_row":
        return supplyItems(hit);
      case "point":
        return [
          {
            label: "Удалить точку",
            danger: true,
            onSelect: () => removeSelected({ kind: "point", key: hit.key, index: hit.index }),
          },
        ];
      case "wire":
        return [
          { label: "Выпрямить", onSelect: () => reset(hit.key) },
          {
            label: "Удалить",
            danger: true,
            onSelect: () => removeSelected({ kind: "wire", key: hit.key }),
          },
        ];
      case "text":
        return [
          {
            label: "Удалить",
            danger: true,
            onSelect: () => removeSelected({ kind: "text", id: hit.id }),
          },
        ];
      default:
        return [];
    }
  };

  const onContextMenu = (e: ReactMouseEvent<SVGSVGElement>) => {
    e.preventDefault();
    const p = toUnitsAt(e.clientX, e.clientY);
    if (!p) return;
    api.panelHit(sheet.index, p.x, p.y, hitTolerance(HIT_PIXELS, screenPerUnit()), e.shiftKey).then((raw) => {
      const hit = allowedHit(raw, e.shiftKey);
      if (!hit) {
        // Empty paper: «Вставить», offered only while the clipboard holds devices.
        if (canPaste) setMenu({ x: e.clientX, y: e.clientY, items: [{ label: "Вставить", onSelect: onPaste }] });
        return;
      }
      onSelect(selectionOfHit(hit));
      const items = menuItems(hit);
      if (items.length > 0) setMenu({ x: e.clientX, y: e.clientY, items });
    }, onError);
  };

  /** A double click on an element opens its settings window; empty paper does nothing. */
  const onDoubleClick = (e: ReactMouseEvent<SVGSVGElement>) => {
    const p = toUnitsAt(e.clientX, e.clientY);
    if (!p) return;
    api.panelHit(sheet.index, p.x, p.y, hitTolerance(HIT_PIXELS, screenPerUnit()), e.shiftKey).then((raw) => {
      const hit = allowedHit(raw, e.shiftKey);
      // A double click on a wire puts a break point there; a point has no settings window of its own.
      if (hit?.what === "wire") {
        api.panelLayoutEdit({ kind: "add_point", index: sheet.index, key: hit.key, x: p.x, y: p.y }).then(() => onEdited(undefined), onError);
        return;
      }
      if (hit && hit.what !== "ref" && hit.what !== "point") onOpenSettings(selectionOfHit(hit));
    }, onError);
  };

  const commitText = (value: string) => {
    const at = textAt;
    setTextAt(null);
    const text = value.trim();
    if (!at || !sheetId || text === "") return;
    api
      .runCommand("set_panel_text", {
        sheet: sheetId,
        x_mm: toMm(at.at.x),
        y_mm: toMm(at.at.y),
        text,
      })
      .then((res) => {
        const id = (res as { text_id?: unknown } | null)?.text_id;
        onEdited(typeof id === "number" ? { kind: "text", id } : undefined);
      }, onError);
  };

  const onDragOver = (e: DragEvent<SVGSVGElement>) => {
    if (Array.from(e.dataTransfer.types).includes(PALETTE_DRAG_TYPE)) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
    }
  };

  /** A palette element dropped on the sheet is placed at the point, and selected. */
  const onDrop = (e: DragEvent<SVGSVGElement>) => {
    const id = e.dataTransfer.getData(PALETTE_DRAG_TYPE);
    if (!id) return;
    e.preventDefault();
    const p = toUnitsAt(e.clientX, e.clientY);
    if (!p) return;
    // «Текст» from «Оформление»: a free text put where it is dropped, edited at once.
    if (id === TEXT_PALETTE_ID) {
      if (!sheetId) return;
      setTextAt({ at: p, left: 0, top: 0 });
      return;
    }
    api
      .panelDrop({ palette_id: id, index: sheet.index, x: p.x, y: p.y })
      .then((res) => onEdited({ kind: "device", id: res.id }), onError);
  };

  const selectedIndex = sheet.items.findIndex((item) => itemIsSelected(item, selection));
  const hoverItem = hovered !== null && hovered !== selectedIndex ? sheet.items[hovered] : null;
  const selectedItem = selectedIndex >= 0 ? sheet.items[selectedIndex] : null;

  // Items under a drag are drawn together, shifted by the drag.
  const ghostKeys = ghost ? (ghost.keys ?? [ghost.key]) : [];
  const ghostItems = sheet.items.filter((item) => !!item.key && ghostKeys.includes(item.key));
  const ghostOps = new Set(ghostItems.flatMap((item) => item.ops));
  // The frame of an item under the drag moves with it, not only when the press is released.
  const followGhost = (item: SheetItem) =>
    ghost && item.key && ghostKeys.includes(item.key) ? `translate(${ghost.dx} ${ghost.dy})` : undefined;

  return (
    <div
      ref={rootRef}
      className="relative min-h-0 flex-1 select-none overflow-hidden rounded-md bg-muted/30"
      style={{ userSelect: "none", WebkitUserSelect: "none" }}
    >
      <svg
        ref={svgRef}
        viewBox={`${view.x} ${view.y} ${view.w} ${view.h}`}
        preserveAspectRatio="xMidYMid meet"
        className="size-full cursor-default touch-none select-none"
        style={{ userSelect: "none", WebkitUserSelect: "none" }}
        // The sheet handles its own drags: the browser must not start selecting text meanwhile.
        // Also with Shift: a Shift press would start the browser's own selection and cancel the drag.
        onMouseDown={(e) => e.preventDefault()}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerLeave={() => {
          setHovered(null);
          setHoverPort(null);
        }}
        onContextMenu={onContextMenu}
        onDoubleClick={onDoubleClick}
        onDragOver={onDragOver}
        onDrop={onDrop}
        role="img"
        aria-label={`Лист: ${sheet.title}`}
      >
        <defs>
          <filter id="panel-paper-shadow" x="-5%" y="-5%" width="110%" height="110%">
            <feDropShadow dx="0" dy="3" stdDeviation="6" floodOpacity="0.35" />
          </filter>
        </defs>
        {/* Paper follows the active theme (--panel-paper). */}
        <rect x={0} y={0} width={sheet.page.w} height={sheet.page.h} fill="var(--panel-paper, #ffffff)" filter="url(#panel-paper-shadow)" />
        {sheet.frame.map((op, i) => renderOp(op, `f${i}`))}
        {sheet.ops.map((op, i) => (ghostOps.has(i) || wirePreview?.[i] ? null : renderOp(op, `o${i}`)))}
        {wirePreview && Object.entries(wirePreview).map(([i, op]) => renderOp(op, `w${i}`))}
        {ghost && ghostItems.length > 0 && (
          <g transform={`translate(${ghost.dx} ${ghost.dy})`}>
            {ghostItems.flatMap((item) => item.ops.map((i) => renderOp(sheet.ops[i], `g${i}`)))}
          </g>
        )}
        {hoverItem && <Highlight item={hoverItem} ops={sheet.ops} strong={false} transform={followGhost(hoverItem)} />}
        {selectedItem?.kind === "point" ? (
          <circle
            cx={selectedItem.bbox[0] + selectedItem.bbox[2] / 2}
            cy={selectedItem.bbox[1] + selectedItem.bbox[3] / 2}
            r={5}
            fill="none"
            stroke="var(--primary)"
            strokeWidth={1.5}
            pointerEvents="none"
          />
        ) : (
          selectedItem && <Highlight item={selectedItem} ops={sheet.ops} strong transform={followGhost(selectedItem)} />
        )}
        {group &&
          sheet.items.map((item, i) =>
            itemInGroup(item, group) ? (
              <Highlight key={`grp${i}`} item={item} ops={sheet.ops} strong transform={followGhost(item)} />
            ) : null,
          )}
        {/* While a wire is dragged from a terminal every supply line is lit; the one under the pointer brightly. */}
        {rubber &&
          sheet.items.map((item, i) =>
            item.kind === "bus" ? (
              <Highlight key={`sup${i}`} item={item} ops={sheet.ops} strong={item.key === busKey(dropTarget)} />
            ) : null,
          )}
        {pointAt && <circle cx={pointAt.x} cy={pointAt.y} r={3} fill="var(--primary)" pointerEvents="none" />}
        {/* The wire being drawn: a solid orthogonal wire that follows the pointer, as a real one. */}
        {rubber && (
          <polyline
            points={`${rubber.from.x},${rubber.from.y} ${rubber.from.x},${rubber.to.y} ${rubber.to.x},${rubber.to.y}`}
            fill="none"
            stroke="var(--panel-ink, #202020)"
            strokeWidth={2}
            strokeLinejoin="miter"
            pointerEvents="none"
          />
        )}
        {frame && (
          <rect
            x={Math.min(frame.from.x, frame.to.x)}
            y={Math.min(frame.from.y, frame.to.y)}
            width={Math.abs(frame.to.x - frame.from.x)}
            height={Math.abs(frame.to.y - frame.from.y)}
            fill="var(--primary)"
            fillOpacity={0.12}
            stroke="var(--primary)"
            strokeOpacity={0.6}
            strokeWidth={2}
            strokeDasharray="6 4"
            pointerEvents="none"
          />
        )}
        {/* A terminal a wire can start from or end on: a small ring, lit as soon as the pointer is over it. */}
        {(() => {
          const at = dropTarget?.what === "port" ? { x: dropTarget.x, y: dropTarget.y } : rubber ? null : hoverPort;
          return at ? (
            <circle cx={at.x} cy={at.y} r={6} fill="none" stroke="var(--primary)" strokeWidth={1.5} pointerEvents="none" />
          ) : null;
        })()}
      </svg>

      {textAt && (
        <input
          aria-label="Новая надпись"
          placeholder="Текст надписи, Enter — записать"
          autoFocus
          className="absolute z-10 h-8 w-72 rounded-md border border-input bg-background px-2 text-sm text-foreground shadow-md"
          style={{ left: textAt.left, top: textAt.top }}
          onKeyDown={(e) => {
            if (e.key === "Enter") commitText(e.currentTarget.value);
            else if (e.key === "Escape") setTextAt(null);
          }}
          onBlur={() => setTextAt(null)}
        />
      )}

      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      {ask && <SheetNumberDialog {...ask} onClose={() => setAsk(null)} />}

      <div className="absolute right-2 top-2 flex gap-1 rounded-md bg-card/90 p-1 shadow-sm">
        <Button variant="ghost" size="icon-sm" aria-label="По размеру" onClick={() => setView(fitBox(sheet.page))}>
          <Maximize2 />
        </Button>
        <Button variant="ghost" size="icon-sm" aria-label="Увеличить" onClick={() => zoomByButton(1 / ZOOM_STEP)}>
          <Plus />
        </Button>
        <Button variant="ghost" size="icon-sm" aria-label="Уменьшить" onClick={() => zoomByButton(ZOOM_STEP)}>
          <Minus />
        </Button>
      </div>
    </div>
  );
}

function renderOp(op: PanelSheet["ops"][number], key: string) {
  const shape = opToSvg(op, true);
  return createElement(shape.tag, { key, ...shape.props }, shape.text);
}

/**
 * The lines of a supply line after its segment at `from` goes to `to`, as the drag shows it while the
 * press is held. The backend moves the line on release.
 */
function moveWireLines(
  wire: SheetItem,
  ops: PanelSheet["ops"],
  move: { axis: "h" | "v"; from: number; to: number },
): Record<number, PanelSheet["ops"][number]> {
  const eps = 0.5;
  const out: Record<number, PanelSheet["ops"][number]> = {};
  for (const i of wire.ops) {
    const op = ops[i];
    if (op.op !== "line") continue;
    const points = op.points.map(([x, y]): [number, number] => {
      if (move.axis === "h") return Math.abs(y - move.from) < eps ? [x, move.to] : [x, y];
      return Math.abs(x - move.from) < eps ? [move.to, y] : [x, y];
    });
    out[i] = { ...op, points };
  }
  return out;
}

/**
 * The preview of a dragged supply line: the segment nearest to the press goes with the pointer
 * along `axis` ("h": up and down, "v": sideways), the line's own vertical (or horizontal) parts
 * stretch, and the wires that end on the segment follow it like the wires of a dragged device.
 */
function dragLine(
  line: SheetItem,
  sheet: PanelSheet,
  axis: "h" | "v",
  start: Point,
  cur: Point,
): Record<number, PanelSheet["ops"][number]> {
  const coords = line.ops.flatMap((i) => {
    const op = sheet.ops[i];
    return op.op === "line" ? op.points.map(([x, y]) => (axis === "h" ? y : x)) : [];
  });
  const press = axis === "h" ? start.y : start.x;
  const from = coords.reduce<number | null>(
    (best, c) => (best === null || Math.abs(c - press) < Math.abs(best - press) ? c : best),
    null,
  );
  if (from === null) return {};
  const delta = axis === "h" ? cur.y - start.y : cur.x - start.x;
  const own = moveWireLines(line, sheet.ops, { axis, from, to: from + delta });
  // The frame the dragged segment stands in: wires that end inside it follow.
  const [x, y, w, h] = line.bbox;
  const frame: [number, number, number, number] = axis === "h" ? [x, from, w, 0] : [from, y, 0, h];
  const follow = followedWires(sheet.items, sheet.ops, [frame], axis === "h" ? 0 : delta, axis === "h" ? delta : 0);
  return { ...follow, ...own };
}

/**
 * Highlight of an item: a wire is lit along its own lines (a box over the whole wire would cover
 * the other drawing); other items get the outline of their box.
 */
function Highlight({
  item,
  ops,
  strong,
  transform,
}: {
  item: SheetItem;
  ops: PanelSheet["ops"];
  strong: boolean;
  transform?: string;
}) {
  if (item.kind !== "wire" && item.kind !== "bus" && item.kind !== "line_row") {
    return (
      <g transform={transform}>
        <Outline bbox={item.bbox} strong={strong} />
      </g>
    );
  }
  return (
    <g pointerEvents="none">
      {item.ops.map((i) => {
        const op = ops[i];
        if (op.op !== "line") return null;
        return (
          <polyline
            key={i}
            points={op.points.map(([x, y]) => `${x},${y}`).join(" ")}
            fill="none"
            stroke="var(--primary)"
            strokeWidth={strong ? 4 : 3}
            strokeOpacity={strong ? 0.6 : 0.35}
            strokeLinecap="round"
            strokeLinejoin="round"
            pointerEvents="none"
          />
        );
      })}
    </g>
  );
}

/** Translucent primary outline over an item's bbox; strong for the selected one. */
function Outline({ bbox, strong }: { bbox: [number, number, number, number]; strong: boolean }) {
  const pad = 4;
  const [x, y, w, h] = bbox;
  return (
    <rect
      x={x - pad}
      y={y - pad}
      width={w + 2 * pad}
      height={h + 2 * pad}
      style={{ fill: "var(--primary)", stroke: "var(--primary)" }}
      fillOpacity={strong ? 0.18 : 0.08}
      strokeOpacity={strong ? 0.9 : 0.45}
      strokeWidth={strong ? 3 : 2}
      pointerEvents="none"
    />
  );
}
