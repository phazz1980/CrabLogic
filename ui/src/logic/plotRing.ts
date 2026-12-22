import type { Sample } from "./plot";

// Match the canvas playback delay. Only advance through received history.
export const PLOT_DELAY = 0.35;
export function advancePlotTime(current: number, latest: number, elapsed: number) {
  const error = latest - PLOT_DELAY - current;
  if (latest < current || error > 1) return Math.max(0, latest - PLOT_DELAY);
  const rate = 1 + Math.max(-0.1, Math.min(0.1, error * 0.5));
  return Math.min(latest, current + Math.max(0, elapsed) * rate);
}

export interface PlotFrame {
  session: number;
  now: number;
  online: boolean;
  traces: { name: string; digital: boolean; points: Sample[]; cursor: number; reset: boolean }[];
}

// Same limit as crab-debug HISTORY. Keep one point before the left edge.
export class SampleRing {
  private slots: Sample[];
  private head = 0;
  private length = 0;
  private snapshot?: Sample[];
  constructor(capacity = 6000) {
    this.slots = new Array(capacity);
  }

  append(points: Sample[], start: number, digital: boolean) {
    const n = this.slots.length;
    for (const p of points) {
      // The board moves the end of a flat digital stretch. The renderer
      // extends the final state to "now", so only transitions are needed.
      if (digital && this.length && this.slots[(this.head + this.length - 1) % n][1] === p[1]) continue;
      this.slots[(this.head + this.length) % n] = p;
      if (this.length === n) this.head = (this.head + 1) % n;
      else this.length++;
      this.snapshot = undefined;
    }
    while (this.length > 1 && this.slots[(this.head + 1) % n][0] < start) {
      this.head = (this.head + 1) % n;
      this.length--;
      this.snapshot = undefined;
    }
    if (!this.snapshot) {
      const out = new Array<Sample>(this.length);
      for (let i = 0; i < this.length; i++) out[i] = this.slots[(this.head + i) % n];
      this.snapshot = out;
    }
    return this.snapshot;
  }
}

export class PlotHistory {
  private rings = new Map<string, SampleRing>();
  private session?: number;
  private cursors: Record<string, number> = {};

  request(seconds: number) {
    return { seconds, session: this.session, cursors: this.cursors };
  }

  merge(frame: PlotFrame, seconds: number): PlotFrame {
    if (frame.session !== this.session) this.rings.clear();
    this.session = frame.session;
    this.cursors = Object.fromEntries(frame.traces.map((t) => [t.name, t.cursor]));
    for (const key of this.rings.keys()) if (!Object.hasOwn(this.cursors, key)) this.rings.delete(key);
    return {
      ...frame,
      traces: frame.traces.map((t) => {
        const ring = (!t.reset && this.rings.get(t.name)) || new SampleRing();
        this.rings.set(t.name, ring);
        return { ...t, points: ring.append(t.points, frame.now - seconds, t.digital) };
      }),
    };
  }
}
