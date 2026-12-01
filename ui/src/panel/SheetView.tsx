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
import { hitTest, opToSvg } from "@crab/shared/panel/ops";
import { supplyActions } from "@crab/shared/panel/supplyEdit";
import {
  itemInGroup,
  itemIsSelected,
  selectionOfHit,
  selectionOfItem,
  mergeGroups,
  toggleInGroup,
  type PanelGroup,
  type PanelSelection,
} from "@crab/shared/panel/selection";

/** Paper margin shown around the page, where the shadow lies. */
const MARGIN = 40;
/**
 * What a hit of the sheet may be, as the Shift key says: with Shift held only a free text is
 * taken (it is the only thing moved with Shift); without it a free text and a contact table are not.
 */
function allowedHit(hit: PanelHit | null, shift: boolean): PanelHit | null {
  if (!hit) return null;
  if (shift) return hit.what === "text" ? hit : null;
  if (hit.what === "text" || hit.what === "label") return null;
  if (hit.what === "symbol" && hit.device.endsWith("/table")) return null;
  return hit;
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
  /** Shift was held at the press: only then a free text is selected and moved. */
  shift: boolean;
  /** Shift was held and an element was under the press: it is neither moved nor panned over. */
  blocked: boolean;
}

interface Guide {
  axis: "h" | "v";
  /** The coordinate of the moved segment (y for a bend, x for a jog), in page units. */
  at: number;
  /** The extent of the segment along the other axis. */
  from: number;
  to: number;
}

interface Ghost {
  key: string;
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
  onOpenSheet,
  onOpenSettings,
}: SheetViewProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const [view, setView] = useState<Box>(() => fitBox(sheet.page));
  const [hovered, setHovered] = useState<number | null>(null);
  const [ghost, setGhost] = useState<Ghost | null>(null);
  // Where a bend (a horizontal segment, moved up and down) or a jog (a vertical one, moved left and
  // right) of a wire will go while the press is held.
  const [guide, setGuide] = useState<Guide | null>(null);
  // The lines of a wire as they will be after the drag, by operation index: shown while a bend
  // or a jog is held, the sheet's own lines of the wire are hidden meanwhile.
  const [wirePreview, setWirePreview] = useState<Record<number, PanelSheet["ops"][number]> | null>(null);
  const [rubber, setRubber] = useState<{ from: Point; to: Point } | null>(null);
  // The group frame drawn by a right-button drag.
  const [frame, setFrame] = useState<{ from: Point; to: Point } | null>(null);
  // What is under the pointer while a wire is dragged from a terminal: a port or a supply line.
  const [dropTarget, setDropTarget] = useState<PanelHit | null>(null);
  const [textAt, setTextAt] = useState<TextAt | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [ask, setAsk] = useState<SheetAsk | null>(null);
  const dragRef = useRef<Gesture | null>(null);

  // A new sheet is shown whole.
  useEffect(() => {
    setView(fitBox(sheet.page));
    setHovered(null);
    setTextAt(null);
  }, [sheet.index, sheet.page.w, sheet.page.h]);

  // Pressing or releasing Shift drops the hover outline: with Shift only texts are outlined, and
  // the next pointer move sets the outline again.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Shift") setHovered(null);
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
      // Only free texts count with Shift: a smaller item over a text must not hide it.
      if (!p) return null;
      const texts = sheet.items.filter((it) => it.kind === "label" && it.key?.startsWith("text:"));
      const found = hitTest(texts, p.x, p.y);
      return found === null ? null : sheet.items.indexOf(texts[found]);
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
      setGhost({ key: hit.key, dx: g.cur.x - g.start.x, dy: g.cur.y - g.start.y });
    } else if (g.mode === "drag" && hit && hit.what === "bus") {
      // A supply line moves up and down only: its horizontal moves to the pointer's height and its
      // vertical parts keep their far end, changing length (as a jog does).
      const bus = sheet.items.find((item) => item.kind === "bus" && item.key === hit.key);
      if (bus) {
        const ys = bus.ops.flatMap((i) => {
          const op = sheet.ops[i];
          return op.op === "line" ? op.points.map(([, y]) => y) : [];
        });
        const from = ys.reduce<number | null>(
          (best, y) => (best === null || Math.abs(y - g.start.y) < Math.abs(best - g.start.y) ? y : best),
          null,
        );
        if (from !== null) {
          setWirePreview(moveWireLines(bus, sheet.ops, { axis: "h", from, to: from + (g.cur.y - g.start.y) }));
        }
      }
    } else if (g.mode === "drag" && hit && hit.what === "jog_level") {
      // A horizontal jog moves up and down: its vertical parts keep their far end and change length.
      const wire = sheet.items.find((item) => (item.kind === "wire" || item.kind === "bus") && item.key === hit.key);
      if (wire) {
        setWirePreview(moveWireLines(wire, sheet.ops, { axis: "h", from: hit.y, to: g.cur.y }));
        const [x, , w] = wire.bbox;
        setGuide({ axis: "h", at: g.cur.y, from: x, to: x + w });
      }
    } else if (g.mode === "drag" && hit && (hit.what === "bend" || hit.what === "jog")) {
      // A bend or jog belongs to a wire or to a bundle of wires (a bus): both are lines of the sheet.
      const wire = sheet.items.find((item) => (item.kind === "wire" || item.kind === "bus") && item.key === hit.key);
      if (wire) {
        setWirePreview(
          hit.what === "bend"
            ? moveWireLines(wire, sheet.ops, { axis: "h", from: hit.y, to: g.cur.y })
            : moveWireLines(wire, sheet.ops, { axis: "v", from: hit.x, to: g.cur.x }),
        );
        const [x, y, w, h] = wire.bbox;
        setGuide(
          hit.what === "bend"
            ? { axis: "h", at: g.cur.y, from: x, to: x + w }
            : { axis: "v", at: g.cur.x, from: y, to: y + h },
        );
      }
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

  const onPointerMove = (e: ReactPointerEvent<SVGSVGElement>) => {
    const g = dragRef.current;
    if (!g) {
      setHovered(localItemAt(e.clientX, e.clientY, e.shiftKey));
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
        case "jog_level":
          await api.panelLayoutEdit({
            kind: "jog_level",
            key: hit.key,
            start: hit.start,
            y: Math.round(g.cur.y),
          });
          onEdited(undefined);
          return;
        case "bend":
          await api.panelLayoutEdit({ kind: "bend", key: hit.key, y: Math.round(g.cur.y) });
          onEdited(selectionOfHit(hit));
          return;
        case "jog":
          await api.panelLayoutEdit({
            kind: "jog",
            key: hit.key,
            start: hit.start,
            both: hit.both,
            x: Math.round(g.cur.x),
          });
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
    setGhost(null);
    setGuide(null);
    setWirePreview(null);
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
      case "symbol":
        return [
          { label: "Вернуть на место", onSelect: () => reset(hit.key) },
          {
            label: "Удалить",
            danger: true,
            onSelect: () => removeSelected({ kind: "device", id: hit.device }),
          },
        ];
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
      case "wire":
        return [
          { label: "Вернуть на место", onSelect: () => reset(hit.key) },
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
      if (!hit) return;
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
      // An element under the double click opens its settings window.
      if (hit && hit.what !== "ref") onOpenSettings(selectionOfHit(hit));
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
  const ghostItem = ghost ? sheet.items.find((item) => item.key === ghost.key) : undefined;
  const ghostOps = new Set(ghostItem?.ops ?? []);
  // The frame of an item under the drag moves with it, not only when the press is released.
  const followGhost = (item: SheetItem) =>
    ghost && item.key === ghost.key ? `translate(${ghost.dx} ${ghost.dy})` : undefined;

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
        onPointerLeave={() => setHovered(null)}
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
        {/* Paper is white in both themes, as a printed PDF is. */}
        <rect x={0} y={0} width={sheet.page.w} height={sheet.page.h} fill="#ffffff" filter="url(#panel-paper-shadow)" />
        {sheet.frame.map((op, i) => renderOp(op, `f${i}`))}
        {sheet.ops.map((op, i) => (ghostOps.has(i) || wirePreview?.[i] ? null : renderOp(op, `o${i}`)))}
        {wirePreview && Object.entries(wirePreview).map(([i, op]) => renderOp(op, `w${i}`))}
        {ghost && ghostItem && (
          <g transform={`translate(${ghost.dx} ${ghost.dy})`}>
            {ghostItem.ops.map((i) => renderOp(sheet.ops[i], `g${i}`))}
          </g>
        )}
        {hoverItem && <Highlight item={hoverItem} ops={sheet.ops} strong={false} transform={followGhost(hoverItem)} />}
        {selectedItem && <Highlight item={selectedItem} ops={sheet.ops} strong transform={followGhost(selectedItem)} />}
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
        {guide &&
          (guide.axis === "h" ? (
            <line
              x1={guide.from}
              x2={guide.to}
              y1={guide.at}
              y2={guide.at}
              stroke="var(--primary)"
              strokeWidth={1.5}
              strokeDasharray="4 3"
              pointerEvents="none"
            />
          ) : (
            <line
              x1={guide.at}
              x2={guide.at}
              y1={guide.from}
              y2={guide.to}
              stroke="var(--primary)"
              strokeWidth={1.5}
              strokeDasharray="4 3"
              pointerEvents="none"
            />
          ))}
        {rubber && (
          <line
            x1={rubber.from.x}
            y1={rubber.from.y}
            x2={rubber.to.x}
            y2={rubber.to.y}
            stroke="var(--primary)"
            strokeWidth={3}
            strokeDasharray="12 6"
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
        {dropTarget?.what === "port" && (
          <circle
            cx={dropTarget.x}
            cy={dropTarget.y}
            r={24}
            fill="none"
            stroke="var(--primary)"
            strokeWidth={4}
            pointerEvents="none"
          />
        )}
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
  const shape = opToSvg(op);
  return createElement(shape.tag, { key, ...shape.props }, shape.text);
}

/**
 * The lines of a wire after a bend (its horizontal segment at `from` goes to `to`, up or down) or a
 * jog (its vertical segment at `from` goes to `to`, left or right). The backend recalculates the wire
 * on release; this is the same movement shown while the press is held.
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
  if (item.kind !== "wire" && item.kind !== "bus") {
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
