// Mock of the simulation for a plain browser (no Tauri): the ports come from the mock logic
// view, values are stored by hand, and time runs on a timer as the backend's frames do.

import type {
  LogicView,
  PortTy,
  SimAction,
  SimEdit,
  SimFrame,
  SimPort,
  ViewBlock,
  ViewPort,
} from "@/api";
import { normalizeSimNumber, type SimBounds } from "@/logic/simFormat";

/** The mock steps time this often, in milliseconds (as the backend's frames come ~10 times a second). */
export const SIM_TICK_MS = 33;
/** The frame keeps this many last notes. */
const NOTES_MAX = 50;

/** Default value of a port by its type: false, 0 or an empty text. */
export function defaultSimValue(ty: PortTy): boolean | number | string {
  if (ty === "bool") return false;
  if (ty === "string") return "";
  return 0;
}

/**
 * How often a bool output flips, in hertz, as the backend estimates it: the flips of the last
 * `windowMs` milliseconds, at least four of them over a span longer than zero; half of the flips
 * per second is the rate (a flip pair is one period). Undefined when the signal is not fast.
 */
export function estimateHz(
  flipTimes: number[],
  nowMs: number,
  windowMs: number,
): number | undefined {
  const from = nowMs - windowMs;
  let n = 0;
  let oldest = 0;
  let newest = 0;
  for (const t of flipTimes) {
    if (t <= from) continue;
    if (n === 0 || t < oldest) oldest = t;
    if (n === 0 || t > newest) newest = t;
    n += 1;
  }
  if (n < 4) return undefined;
  const span = newest - oldest;
  if (span <= 0) return undefined;
  return Math.max(1, Math.round(((n - 1) * 500) / span));
}

/** Fields of a port that says how it is set by hand; absent fields are left out, not null. */
export type SimEditFields = Pick<SimPort, "edit" | "hint" | "min" | "max" | "int">;

/** Pin number of a block, from its note («GPIO34»), or null. */
function pinOf(block: ViewBlock): string | null {
  const m = /GPIO(\d+)/.exec(block.note ?? "");
  return m ? m[1] : null;
}

/** Edit type of a port by its type: bool, text or number. */
function editByTy(ty: PortTy): SimEdit {
  if (ty === "bool") return "bool";
  if (ty === "string") return "text";
  return "number";
}

/**
 * How an output is set by hand, or null when the schematic computes it. Analog inputs are read
 * as ADC counts; digital inputs and variable reads take the edit by their type.
 */
export function editOf(block: ViewBlock, port: ViewPort): SimEditFields | null {
  if (block.kind === "analog_in") {
    const pin = pinOf(block);
    const fields: SimEditFields = { edit: "number", min: 0, max: 4095, int: true };
    fields.hint = pin !== null ? `Пин ${pin}: отсчёты АЦП` : "Отсчёты АЦП";
    return fields;
  }
  if (block.kind === "digital_in" || block.kind === "var_get") {
    return { edit: editByTy(port.ty) };
  }
  return null;
}

/**
 * Ports of the whole logic: every output of every block, keyed `block.port`. A port that is set by
 * hand keeps its value from `previous` when it is still set by hand the same way.
 */
export function buildSimPorts(
  view: LogicView,
  previous?: Record<string, SimPort>,
): Record<string, SimPort> {
  const ports: Record<string, SimPort> = {};
  for (const block of view.blocks) {
    for (const out of block.outputs) {
      const key = `${block.id}.${out.name}`;
      const edit = editOf(block, out);
      const old = previous?.[key];
      const value =
        edit !== null && old !== undefined && old.edit === edit.edit
          ? old.value
          : defaultSimValue(out.ty);
      ports[key] = edit ? { value, ...edit } : { value };
    }
  }
  return ports;
}

/** Copy of the ports, so that a frame does not share objects with the engine. */
function copyPorts(ports: Record<string, SimPort>): Record<string, SimPort> {
  return Object.fromEntries(Object.entries(ports).map(([k, p]) => [k, { ...p }]));
}

/** Bounds of a port for `normalizeSimNumber`. */
function boundsOf(port: SimPort): SimBounds {
  return { min: port.min, max: port.max, int: port.int };
}

/** Check of a typed value against the edit of its port; returns the value to store. */
export function coerceSimValue(port: SimPort, value: unknown): boolean | number | string {
  if (port.edit === "bool") {
    if (typeof value !== "boolean") throw new Error("Нужно логическое значение (да или нет)");
    return value;
  }
  if (port.edit === "number") {
    if (typeof value !== "number" || !Number.isFinite(value)) throw new Error("Нужно число");
    return normalizeSimNumber(value, boundsOf(port));
  }
  if (typeof value !== "string") throw new Error("Нужен текст");
  return value;
}

/**
 * The simulation of the mock. `emit` gets every new frame. Time does not run until `control("run")`;
 * a test can drive `control("step")`, `set` and `sync` without any timer.
 */
export class MockSim {
  private ports: Record<string, SimPort>;
  private timeMs = 0;
  private speed = 1;
  private running = false;
  private notes: string[] = [];
  private timer: ReturnType<typeof setInterval> | null = null;
  private readonly emit: (frame: SimFrame) => void;

  constructor(view: LogicView, emit: (frame: SimFrame) => void) {
    this.ports = buildSimPorts(view);
    this.emit = emit;
  }

  /** The current frame, as the backend sends it. */
  frame(): SimFrame {
    return {
      running: this.running,
      time_ms: this.timeMs,
      speed: this.speed,
      notes: [...this.notes],
      ports: copyPorts(this.ports),
    };
  }

  /** Runs a command of the control bar: run, pause, step (by `stepMs`) or reset the time. */
  control(action: SimAction, stepMs?: number): void {
    switch (action) {
      case "run":
        if (!this.running) {
          this.running = true;
          this.timer = setInterval(() => this.tick(), SIM_TICK_MS);
        }
        break;
      case "pause":
        this.halt();
        break;
      case "step":
        this.timeMs += stepMs ?? 100;
        break;
      case "reset":
        this.timeMs = 0;
        break;
    }
    this.emit(this.frame());
  }

  /** One tick of running time: 100 ms of the logic at the current speed. */
  tick(): void {
    this.timeMs += SIM_TICK_MS * this.speed;
    this.emit(this.frame());
  }

  /** Sets the speed (0.1, 1, 10 or 100). */
  setSpeed(speed: number): void {
    if (!Number.isFinite(speed) || speed <= 0) throw new Error("Скорость должна быть больше нуля");
    this.speed = speed;
    this.emit(this.frame());
  }

  /** Sets an output that is set by hand. A port that the schematic computes cannot be set. */
  set(key: string, value: unknown): void {
    const port = this.ports[key];
    if (!port) throw new Error(`Выход «${key}» не найден`);
    if (!port.edit) throw new Error(`выход «${key}» вычисляется схемой, задать его нельзя`);
    port.value = coerceSimValue(port, value);
    this.emit(this.frame());
  }

  /** The logic changed: ports are rebuilt, the values set by hand stay. */
  sync(view: LogicView): void {
    this.ports = buildSimPorts(view, this.ports);
    this.emit(this.frame());
  }

  /** Adds a note to the frame; the last notes are kept. */
  note(text: string): void {
    this.notes = [...this.notes, text].slice(-NOTES_MAX);
  }

  /** Stops the timer; the engine is not used after this. */
  dispose(): void {
    this.halt();
  }

  private halt(): void {
    this.running = false;
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
  }
}

// ---- the mock engine shared by the api wrapper ----

const mockListeners = new Set<(frame: SimFrame) => void>();
let mockEngine: MockSim | null = null;

function emitMock(frame: SimFrame): void {
  for (const cb of mockListeners) cb(frame);
}

/** Starts the mock simulation of `view`; a running one is stopped first. */
export function mockSimStart(view: LogicView): SimFrame {
  mockEngine?.dispose();
  mockEngine = new MockSim(view, emitMock);
  return mockEngine.frame();
}

/** Stops the mock simulation. */
export function mockSimStop(): void {
  mockEngine?.dispose();
  mockEngine = null;
}

/** The running mock simulation; throws when none runs. */
export function mockSimEngine(): MockSim {
  if (!mockEngine) throw new Error("Симуляция не запущена");
  return mockEngine;
}

/** Subscribes to the mock frames; the result unsubscribes. */
export function mockSimSubscribe(cb: (frame: SimFrame) => void): () => void {
  mockListeners.add(cb);
  return () => {
    mockListeners.delete(cb);
  };
}
