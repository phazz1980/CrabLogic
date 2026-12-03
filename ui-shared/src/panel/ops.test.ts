import { describe, expect, it } from "vitest";
import type { SheetItem, SheetOp } from "../api";
import { DASH_PATTERN, hitTest, itemKindLabel, opToSvg, SHEET_FONT_FAMILY } from "./ops";

describe("opToSvg", () => {
  it("draws a solid line as a butt-capped polyline without dash", () => {
    const shape = opToSvg({ op: "line", points: [[10, 20], [30, 40]], width: 2, dashed: false, rgb: "#202020" });
    expect(shape.tag).toBe("polyline");
    expect(shape.props.points).toBe("10,20 30,40");
    expect(shape.props.stroke).toBe("#202020");
    expect(shape.props.strokeWidth).toBe(2);
    expect(shape.props.strokeLinecap).toBe("butt");
    expect(shape.props.fill).toBe("none");
    expect("strokeDasharray" in shape.props).toBe(false);
  });

  it("adds the dash pattern to a dashed line", () => {
    const shape = opToSvg({ op: "line", points: [[0, 0], [5, 5]], width: 1, dashed: true, rgb: "#000000" });
    expect(shape.props.strokeDasharray).toBe(DASH_PATTERN);
  });

  it("draws a rect outline with width and height", () => {
    const shape = opToSvg({ op: "rect", x: 1, y: 2, w: 30, h: 40, width: 1.5, rgb: "#111111" });
    expect(shape.tag).toBe("rect");
    expect(shape.props).toMatchObject({ x: 1, y: 2, width: 30, height: 40, fill: "none", strokeWidth: 1.5 });
  });

  it("draws a circle outline and a filled dot", () => {
    const ring = opToSvg({ op: "circle", x: 5, y: 6, r: 7, width: 2, rgb: "#222222" });
    expect(ring.tag).toBe("circle");
    expect(ring.props).toMatchObject({ cx: 5, cy: 6, r: 7, fill: "none", strokeWidth: 2 });
    const dot = opToSvg({ op: "dot", x: 5, y: 6, r: 3, rgb: "#333333" });
    expect(dot.tag).toBe("circle");
    expect(dot.props).toMatchObject({ cx: 5, cy: 6, r: 3, fill: "#333333", stroke: "none" });
  });

  it("maps text alignment to the anchor and centres it on the baseline", () => {
    const anchor = (align: "left" | "center" | "right") => {
      const op: SheetOp = { op: "text", x: 0, y: 0, text: "A", size: 14, align, bold: false, turn: 0, rgb: "#000" };
      return opToSvg(op).props.textAnchor;
    };
    expect(anchor("left")).toBe("start");
    expect(anchor("center")).toBe("middle");
    expect(anchor("right")).toBe("end");
  });

  it("sets bold weight, size, font and content of text", () => {
    const shape = opToSvg({ op: "text", x: 3, y: 4, text: "QF1", size: 20, align: "left", bold: true, turn: 0, rgb: "#000" });
    expect(shape.tag).toBe("text");
    expect(shape.text).toBe("QF1");
    expect(shape.props).toMatchObject({
      x: 3,
      y: 4,
      fontSize: 20,
      fontWeight: 700,
      dominantBaseline: "central",
      fontFamily: SHEET_FONT_FAMILY,
    });
    expect("transform" in shape.props).toBe(false);
  });

  it("turns text by 90 degrees per quarter turn around its anchor, counter-clockwise", () => {
    const turned = (turn: number) =>
      opToSvg({ op: "text", x: 10, y: 50, text: "L1", size: 12, align: "center", bold: false, turn, rgb: "#000" }).props.transform;
    expect(turned(0)).toBeUndefined();
    expect(turned(1)).toBe("rotate(-90 10 50)");
    expect(turned(2)).toBe("rotate(-180 10 50)");
    expect(turned(3)).toBe("rotate(-270 10 50)");
    expect(turned(4)).toBeUndefined();
  });

  it("maps schematic colours to CSS theme variables when themed is true", () => {
    const line = opToSvg({ op: "line", points: [[0, 0], [10, 0]], width: 1, dashed: false, rgb: "#202020" }, true);
    expect(line.props.stroke).toBe("var(--panel-ink, #202020)");
    const weak = opToSvg({ op: "text", x: 0, y: 0, text: "x", size: 10, align: "left", bold: false, turn: 0, rgb: "#707070" }, true);
    expect(weak.props.fill).toBe("var(--panel-weak, #707070)");
    const earth = opToSvg({ op: "line", points: [[0, 0], [0, 10]], width: 1, dashed: false, rgb: "#2e8b3a" }, true);
    expect(earth.props.stroke).toBe("var(--panel-earth, #2e8b3a)");
    const low = opToSvg({ op: "line", points: [[0, 0], [0, 10]], width: 1, dashed: false, rgb: "#2a5db0" }, true);
    expect(low.props.stroke).toBe("var(--panel-low, #2a5db0)");
  });
});

function item(x: number, y: number, w: number, h: number): SheetItem {
  return { kind: "symbol", ops: [], bbox: [x, y, w, h] };
}

describe("hitTest", () => {
  it("returns null when no bbox contains the point", () => {
    expect(hitTest([item(0, 0, 10, 10)], 50, 50)).toBeNull();
  });

  it("picks the item with the smallest bbox among the ones that contain the point", () => {
    const items = [item(0, 0, 100, 100), item(40, 40, 10, 10), item(20, 20, 50, 50)];
    expect(hitTest(items, 45, 45)).toBe(1);
    expect(hitTest(items, 25, 25)).toBe(2);
    expect(hitTest(items, 5, 5)).toBe(0);
  });

  it("counts the edges of a bbox as inside", () => {
    expect(hitTest([item(10, 10, 10, 10)], 20, 20)).toBe(0);
  });
});

describe("itemKindLabel", () => {
  it("names each item kind in Russian", () => {
    expect(itemKindLabel("symbol")).toBe("Устройство");
    expect(itemKindLabel("wire")).toBe("Провод");
    expect(itemKindLabel("label")).toBe("Надпись");
    expect(itemKindLabel("bus")).toBe("Шина");
    expect(itemKindLabel("line_row")).toBe("Линия питания");
  });
});
