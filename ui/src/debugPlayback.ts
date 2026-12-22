import type { DebugFrame, DebugPort, DebugSample } from "@crab/shared/api";

/** Default playback delay behind the latest board time (ms), matching `crab-editor`. */
const DEFAULT_DELAY_MS = 350;
/** Maximum buffered samples retained per port to keep memory bounded. */
const MAX_BUFFER_PER_PORT = 256;

interface PortTrack {
  kind: "bool" | "number";
  samples: DebugSample[];
}

/**
 * Buffers timestamped debug samples from incoming `DebugFrame`s and plays them back smoothly
 * between polls. Booleans step at their exact event timestamps; numbers interpolate linearly
 * between adjacent samples (integers rounded to the nearest whole number).
 */
export class DebugPlayback {
  private tracks = new Map<string, PortTrack>();
  private base: DebugFrame | null = null;
  /** `hostNowMs - boardSessionMs` anchored to the latest frame carrying a timeline. */
  private clockOffsetMs: number | null = null;
  private delayMs = DEFAULT_DELAY_MS;

  reset(): void {
    this.tracks.clear();
    this.base = null;
    this.clockOffsetMs = null;
    this.delayMs = DEFAULT_DELAY_MS;
  }

  /** Accepts a new frame from the backend and appends any fresh timeline samples. */
  push(frame: DebugFrame, hostNowMs: number): void {
    if (!frame.connected || !frame.online) {
      this.reset();
      this.base = frame;
      return;
    }

    this.base = frame;
    // Clear tracks for ports that are currently forced so they show immediately.
    for (const [key, port] of Object.entries(frame.ports)) {
      if (port.forced) this.tracks.delete(key);
    }

    const timeline = frame.timeline;
    if (!timeline) return;

    const observedOffset = hostNowMs - timeline.now_ms;
    if (this.clockOffsetMs === null || Math.abs(observedOffset - this.clockOffsetMs) > 250) {
      this.clockOffsetMs = observedOffset;
    } else {
      // Gently track small clock/IPC jitter without jumping playback backwards.
      this.clockOffsetMs += (observedOffset - this.clockOffsetMs) * 0.2;
    }
    this.delayMs = timeline.delay_ms;

    for (const [key, incoming] of Object.entries(timeline.samples)) {
      if (incoming.length === 0) continue;
      // Forced ports display the hand-set value immediately, bypassing the buffer.
      if (frame.ports[key]?.forced) {
        this.tracks.delete(key);
        continue;
      }

      const kind = typeof incoming[0].v === "boolean" ? "bool" : "number";
      let track = this.tracks.get(key);
      if (!track || track.kind !== kind) {
        track = { kind, samples: [] };
        this.tracks.set(key, track);
      }

      for (const s of incoming) {
        const last = track.samples[track.samples.length - 1];
        if (!last || s.t > last.t) {
          track.samples.push(s);
        } else if (s.t === last.t) {
          track.samples[track.samples.length - 1] = s;
        }
      }

      this.pruneTrack(track, this.targetTimeMs(hostNowMs));
    }
  }

  /** Whether any track still has samples scheduled after the current playback cursor. */
  hasPending(hostNowMs: number): boolean {
    if (!this.base || !this.base.connected || !this.base.online || this.clockOffsetMs === null) {
      return false;
    }
    const target = this.targetTimeMs(hostNowMs);
    for (const track of this.tracks.values()) {
      const last = track.samples[track.samples.length - 1];
      if (last && last.t > target) return true;
    }
    return false;
  }

  /** Produces a `DebugFrame` whose port values reflect the playback buffer at `hostNowMs`. */
  frameAt(hostNowMs: number): DebugFrame | null {
    if (!this.base) return null;
    if (!this.base.connected || !this.base.online || this.clockOffsetMs === null || this.tracks.size === 0) {
      return this.base;
    }

    const target = this.targetTimeMs(hostNowMs);
    let ports: Record<string, DebugPort> | null = null;

    for (const [key, track] of this.tracks) {
      const basePort = this.base.ports[key];
      if (!basePort || basePort.forced || track.samples.length === 0) continue;

      this.pruneTrack(track, target);
      const isInt = typeof basePort.value === "number" && Number.isInteger(basePort.value) && isAllIntegers(track.samples);
      const sampled = sampleTrack(track, target, isInt);
      if (sampled === undefined || sampled === basePort.value) continue;

      if (!ports) ports = { ...this.base.ports };
      ports[key] = { ...basePort, value: sampled };
    }

    return ports ? { ...this.base, ports } : this.base;
  }

  private targetTimeMs(hostNowMs: number): number {
    return hostNowMs - (this.clockOffsetMs ?? 0) - this.delayMs;
  }

  /** Drops samples older than the one immediately preceding `target` and caps total length. */
  private pruneTrack(track: PortTrack, target: number): void {
    const samples = track.samples;
    let firstAfter = 0;
    while (firstAfter < samples.length && samples[firstAfter].t <= target) {
      firstAfter++;
    }
    const drop = Math.max(0, firstAfter - 1);
    if (drop > 0) samples.splice(0, drop);
    if (samples.length > MAX_BUFFER_PER_PORT) {
      samples.splice(0, samples.length - MAX_BUFFER_PER_PORT);
    }
  }
}

function isAllIntegers(samples: DebugSample[]): boolean {
  for (let i = 0; i < samples.length; i++) {
    const v = samples[i].v;
    if (typeof v !== "number" || !Number.isInteger(v)) return false;
  }
  return true;
}

function sampleTrack(track: PortTrack, target: number, isInt: boolean): boolean | number | undefined {
  const samples = track.samples;
  if (samples.length === 0) return undefined;
  if (target <= samples[0].t) return samples[0].v;

  for (let i = 0; i < samples.length - 1; i++) {
    const a = samples[i];
    const b = samples[i + 1];
    if (target >= a.t && target < b.t) {
      if (track.kind === "bool") return a.v;
      const span = b.t - a.t;
      if (span <= 0) return b.v;
      const ratio = (target - a.t) / span;
      const av = a.v as number;
      const bv = b.v as number;
      const lerped = av + (bv - av) * ratio;
      return isInt ? Math.round(lerped) : lerped;
    }
  }

  return samples[samples.length - 1].v;
}
