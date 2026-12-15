/** Corner radius of the link bends, sheet px. */
export const EDGE_RADIUS = 4;

/** Length of the straight stub that leaves a port before the link turns (React Flow's default is 20). */
export const EDGE_STUB = 10;

/** Grid of the sheet: hand-set bends snap to it. */
export const GRID = 10;

export interface Pt {
  x: number;
  y: number;
}

export interface LaidWire {
  points: [number, number][];
  /** Only the first path of a net starts at its output; the rest start on the trunk. */
  fromSource: boolean;
}

export interface WireShape {
  /** A link going forward has a vertical segment (`bend`) as well as the horizontal one. */
  forward: boolean;
  /** The path with a hand-set horizontal segment; `undefined` when React Flow's smooth step path is used. */
  path?: string;
  /** Centre for React Flow's smooth step path: `centerX` of a forward link, `centerY` of a backward one. */
  centerX?: number;
  centerY?: number;
  /** Handle of the vertical segment (forward links only). */
  vertical: Pt | null;
  /** Handle of the horizontal segment. */
  horizontal: Pt;
  /** Where this wire leaves the trunk of its signal: a dot. */
  junction?: Pt;
}

/**
 * Where the handles of a link sit and how its path is drawn. `bend` is the x of the vertical segment
 * (forward links), `bendY` the y of the horizontal one; both are sheet px and already clamped
 * or snapped by the caller when set by hand.
 *
 * A forward link with `bendY` gets its own path: stub, vertical at `bend`, horizontal at `bendY`,
 * vertical at the target's stub, stub into the target. Other links keep React Flow's smooth step path.
 */
export function wireShape(src: Pt, dst: Pt, bend?: number, bendY?: number, laid?: LaidWire): WireShape {
  const forward = dst.x > src.x + 2 * GRID;
  if (laid && bend === undefined && bendY === undefined) {
    const routed = routedShape(src, dst, forward, laid);
    if (routed) return routed;
  }
  if (!forward) {
    const y = bendY ?? (src.y + dst.y) / 2;
    return {
      forward,
      centerY: bendY,
      vertical: null,
      horizontal: { x: (src.x + dst.x) / 2, y },
    };
  }
  // The vertical segment stays between the two stubs; the automatic one is halfway.
  const vx = Math.min(Math.max(bend ?? (src.x + dst.x) / 2, src.x + GRID), dst.x - GRID);
  if (bendY === undefined) {
    // Automatic path: the horizontal handle sits on the segment into the target.
    const r = dst.x - EDGE_STUB;
    return {
      forward,
      centerX: bend === undefined ? undefined : vx,
      vertical: { x: vx, y: (src.y + dst.y) / 2 },
      horizontal: { x: (vx + r) / 2, y: dst.y },
    };
  }
  const r = dst.x - EDGE_STUB;
  const points: Pt[] = [
    src,
    { x: src.x + EDGE_STUB, y: src.y },
    { x: vx, y: src.y },
    { x: vx, y: bendY },
    { x: r, y: bendY },
    { x: r, y: dst.y },
    dst,
  ];
  return {
    forward,
    path: roundedPath(points, EDGE_RADIUS),
    vertical: { x: vx, y: (src.y + bendY) / 2 },
    horizontal: { x: (vx + r) / 2, y: bendY },
  };
}

/** A handle sits a little outside the port of its block, which is where the router ends a wire. */
const atPort = (p: Pt, port: Pt) => Math.abs(p.x - port.x) <= 12 && Math.abs(p.y - port.y) <= 2;

/**
 * The wire `crab-layout` laid around the blocks; `null` while its ends are off the ports (a block
 * being dragged: the router runs again on the drop).
 */
function routedShape(src: Pt, dst: Pt, forward: boolean, laid: LaidWire): WireShape | null {
  const { fromSource } = laid;
  const points = laid.points.map(([x, y]) => ({ x, y }));
  const first = points[0];
  const last = points[points.length - 1];
  if (points.length < 2 || !atPort(last, dst) || (fromSource && !atPort(first, src))) return null;
  // The rendered handles sit outside the model ports. Adapt the ends with orthogonal
  // segments; shifting an endpoint of a vertical segment would make it diagonal.
  if (fromSource) points.unshift(src, { x: first.x, y: src.y });
  points.push({ x: last.x, y: dst.y }, dst);
  const corners = simplify(points);
  const middles = corners.slice(1).map((b, i) => {
    const a = corners[i];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, len: Math.abs(b.x - a.x), up: a.x === b.x };
  });
  const longest = middles.reduce((best, m) => (!m.up && m.len > best.len ? m : best), middles[0]);
  const turn = middles.find((m) => m.up);
  return {
    forward,
    path: roundedPath(points, EDGE_RADIUS),
    vertical: forward && turn ? { x: turn.x, y: turn.y } : null,
    horizontal: { x: longest.x, y: longest.y },
    junction: fromSource ? undefined : points[0],
  };
}

const near = (a: Pt, b: Pt) => Math.abs(a.x - b.x) < 0.5 && Math.abs(a.y - b.y) < 0.5;

/** Drops repeated points and the middle point of a straight run: a segment of no length has no direction. */
function simplify(points: Pt[]): Pt[] {
  const out: Pt[] = [];
  for (const q of points) {
    const last = out[out.length - 1];
    if (last && near(last, q)) continue;
    while (out.length >= 2) {
      const a = out[out.length - 2];
      const b = out[out.length - 1];
      const cross = (b.x - a.x) * (q.y - b.y) - (b.y - a.y) * (q.x - b.x);
      if (Math.abs(cross) > 0.5) break;
      out.pop();
    }
    out.push(q);
  }
  return out;
}

function towards(from: Pt, to: Pt, len: number): Pt {
  const d = Math.hypot(to.x - from.x, to.y - from.y);
  return { x: from.x + ((to.x - from.x) * len) / d, y: from.y + ((to.y - from.y) * len) / d };
}

/** SVG path through the points, each bend rounded by `radius` (less on a short segment). */
export function roundedPath(points: Pt[], radius: number): string {
  const p = simplify(points);
  let d = `M${p[0].x},${p[0].y}`;
  for (let i = 1; i < p.length - 1; i++) {
    const a = p[i - 1];
    const b = p[i];
    const c = p[i + 1];
    const r = Math.min(radius, Math.hypot(a.x - b.x, a.y - b.y) / 2, Math.hypot(c.x - b.x, c.y - b.y) / 2);
    const s = towards(b, a, r);
    const e = towards(b, c, r);
    d += `L${s.x},${s.y}Q${b.x},${b.y} ${e.x},${e.y}`;
  }
  const last = p[p.length - 1];
  return `${d}L${last.x},${last.y}`;
}
