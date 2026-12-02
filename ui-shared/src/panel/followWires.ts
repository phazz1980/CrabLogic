// Wires that follow dragged symbols on a sheet: the drag preview of the wire lines.
// Kept free of React so that the geometry is testable.

import type { SheetItem, SheetOp } from "../api";

type Point = [number, number];

/** How far (sheet units) outside a moved frame a wire end still counts as attached to it. */
const ATTACH_MARGIN = 4;
/** How close (sheet units) a dot centre must be to a wire end to move with it. */
const DOT_TOLERANCE = 0.5;

/** Drops consecutive duplicate points, so no zero-length segment is left. */
function dedupe(points: Point[]): Point[] {
  return points.filter((p, i) => i === 0 || p[0] !== points[i - 1][0] || p[1] !== points[i - 1][1]);
}

/**
 * A wire polyline after its ends moved. Both ends moved: the whole wire moves by (dx, dy).
 * One end moved: that end moves and its neighbour moves along, so the segment stays orthogonal.
 * A two-point wire becomes a Z through the middle, unless the moved end lines up with the other one.
 */
export function followPoints(
  points: Point[],
  startMoved: boolean,
  endMoved: boolean,
  dx: number,
  dy: number,
): Point[] {
  if (startMoved && endMoved) return points.map(([x, y]) => [x + dx, y + dy]);
  if (!startMoved && !endMoved) return points.map(([x, y]) => [x, y]);

  // The moved end is the first point or the last one; `near` is its neighbour.
  const last = points.length - 1;
  const movedIndex = startMoved ? 0 : last;
  const otherIndex = startMoved ? last : 0;
  const [mx, my] = points[movedIndex];
  const moved: Point = [mx + dx, my + dy];
  const other = points[otherIndex];

  if (points.length === 2) {
    const [ox, oy] = other;
    const [nx, ny] = moved;
    const start: Point = startMoved ? moved : [ox, oy];
    const end: Point = startMoved ? [ox, oy] : moved;
    if (mx === ox) {
      // Vertical segment: a Z through the middle height, or straight when the x lines up.
      if (nx === ox) return [start, end];
      const midY = (ny + oy) / 2;
      return dedupe([start, [start[0], midY], [end[0], midY], end]);
    }
    if (my === oy) {
      // Horizontal segment: a Z through the middle x, or straight when the y lines up.
      if (ny === oy) return [start, end];
      const midX = (nx + ox) / 2;
      return dedupe([start, [midX, start[1]], [midX, end[1]], end]);
    }
    return [start, end];
  }

  const out = points.map(([x, y]) => [x, y] as Point);
  out[movedIndex] = moved;
  const neighbourIndex = startMoved ? 1 : last - 1;
  const [nbx, nby] = points[neighbourIndex];
  if (nbx === mx) out[neighbourIndex] = [nbx + dx, nby];
  else if (nby === my) out[neighbourIndex] = [nbx, nby + dy];
  return dedupe(out);
}

/**
 * The drawing ops of the wires that follow a drag: a changed `line` for each wire with a moved end,
 * and moved `dot`s at the moved ends. `moved` holds the bboxes of the dragged symbols.
 */
export function followedWires(
  items: SheetItem[],
  ops: SheetOp[],
  moved: [number, number, number, number][],
  dx: number,
  dy: number,
): Record<number, SheetOp> {
  const attached = (p: Point) =>
    moved.some(
      ([x, y, w, h]) =>
        p[0] >= x - ATTACH_MARGIN &&
        p[0] <= x + w + ATTACH_MARGIN &&
        p[1] >= y - ATTACH_MARGIN &&
        p[1] <= y + h + ATTACH_MARGIN,
    );
  const result: Record<number, SheetOp> = {};

  for (const item of items) {
    if (item.kind !== "wire") continue;
    const lineIndex = item.ops.find((i) => ops[i].op === "line");
    if (lineIndex === undefined) continue;
    const line = ops[lineIndex];
    if (line.op !== "line") continue;

    const first = line.points[0];
    const lastPoint = line.points[line.points.length - 1];
    const startMoved = attached(first);
    const endMoved = attached(lastPoint);
    if (!startMoved && !endMoved) continue;

    result[lineIndex] = { ...line, points: followPoints(line.points, startMoved, endMoved, dx, dy) };

    const movedEnds: Point[] = [];
    if (startMoved) movedEnds.push(first);
    if (endMoved) movedEnds.push(lastPoint);
    const bothMoved = startMoved && endMoved;
    for (const i of item.ops) {
      const op = ops[i];
      if (op.op !== "dot") continue;
      const follows =
        bothMoved ||
        movedEnds.some(
          ([x, y]) => Math.abs(op.x - x) <= DOT_TOLERANCE && Math.abs(op.y - y) <= DOT_TOLERANCE,
        );
      if (follows) result[i] = { ...op, x: op.x + dx, y: op.y + dy };
    }
  }
  return result;
}
