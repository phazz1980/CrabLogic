// Pure helpers of the panel sheet view: drawing ops to SVG attributes, hit test, item names.
// Kept free of React so that the mapping is testable.

import type { SheetItem, SheetItemKind, SheetOp, TextAlign } from "../api";

/** One SVG element: its tag, attributes in React names, and the text content for `text`. */
export interface SvgShape {
  tag: "polyline" | "rect" | "circle" | "text";
  props: Record<string, string | number>;
  text?: string;
}

/** Font of the sheets: GOST type B when installed, otherwise a narrow sans. */
export const SHEET_FONT_FAMILY = `"OpenGost Type B TT", "GOST type B", "Arial Narrow", sans-serif`;

/** Dash pattern of the mechanical links, in sheet units (quarter millimetres). */
export const DASH_PATTERN = "12 6";

const TEXT_ANCHOR: Record<TextAlign, string> = {
  left: "start",
  center: "middle",
  right: "end",
};

/** Maps known schematic colours to theme CSS variables when `themed` is enabled. */
export function themedColor(rgb: string): string {
  switch (rgb.toLowerCase()) {
    case "#202020":
    case "#000000":
      return "var(--panel-ink, #202020)";
    case "#707070":
      return "var(--panel-weak, #707070)";
    case "#2e8b3a":
      return "var(--panel-earth, #2e8b3a)";
    case "#2a5db0":
      return "var(--panel-low, #2a5db0)";
    default:
      return rgb;
  }
}

/** Maps one drawing op to the SVG element that draws it. */
export function opToSvg(op: SheetOp, themed = false): SvgShape {
  const color = themed ? themedColor(op.rgb) : op.rgb;
  switch (op.op) {
    case "line": {
      const props: Record<string, string | number> = {
        points: op.points.map(([x, y]) => `${x},${y}`).join(" "),
        fill: "none",
        stroke: color,
        strokeWidth: op.width,
        strokeLinecap: "butt",
      };
      if (op.dashed) props.strokeDasharray = DASH_PATTERN;
      return { tag: "polyline", props };
    }
    case "rect":
      return {
        tag: "rect",
        props: {
          x: op.x,
          y: op.y,
          width: op.w,
          height: op.h,
          fill: "none",
          stroke: color,
          strokeWidth: op.width,
        },
      };
    case "circle":
      return {
        tag: "circle",
        props: { cx: op.x, cy: op.y, r: op.r, fill: "none", stroke: color, strokeWidth: op.width },
      };
    case "dot":
      return { tag: "circle", props: { cx: op.x, cy: op.y, r: op.r, fill: color, stroke: "none" } };
    case "text": {
      const props: Record<string, string | number> = {
        x: op.x,
        y: op.y,
        textAnchor: TEXT_ANCHOR[op.align],
        dominantBaseline: "central",
        fontFamily: SHEET_FONT_FAMILY,
        fontSize: op.size,
        fontWeight: op.bold ? 700 : 400,
        fill: color,
      };
      const turn = ((op.turn % 4) + 4) % 4;
      if (turn) props.transform = `rotate(${-90 * turn} ${op.x} ${op.y})`;
      return { tag: "text", props, text: op.text };
    }
  }
}

/** The item under a point of the sheet: the one with the smallest bbox that contains it. */
export function hitTest(items: SheetItem[], x: number, y: number): number | null {
  let best: number | null = null;
  let bestArea = Infinity;
  items.forEach((item, i) => {
    const [bx, by, bw, bh] = item.bbox;
    if (x < bx || x > bx + bw || y < by || y > by + bh) return;
    const area = bw * bh;
    if (area < bestArea) {
      bestArea = area;
      best = i;
    }
  });
  return best;
}

const ITEM_KIND_LABEL: Record<SheetItemKind, string> = {
  symbol: "Устройство",
  wire: "Провод",
  label: "Надпись",
  bus: "Шина",
  line_row: "Линия питания",
  point: "Точка излома",
};

/** The Russian name of an item kind, as the right panel shows it. */
export function itemKindLabel(kind: SheetItemKind): string {
  return ITEM_KIND_LABEL[kind];
}
