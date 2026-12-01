import { useSyncExternalStore } from "react";
import type { SimFrame } from "@crab/shared/api";

/**
 * The latest simulation frame, outside React state: frames come ten times a second, and only the
 * parts that show them (the canvas values, the simulation bar) subscribe. Kept in App state they
 * redrew the whole window — tree, library, panels — on every frame.
 */
let current: SimFrame | null = null;
const listeners = new Set<() => void>();

export function setSimFrame(frame: SimFrame | null): void {
  if (frame === current) return;
  current = frame;
  for (const listener of listeners) listener();
}

export function simFrame(): SimFrame | null {
  return current;
}

/** Calls `listener` on every new frame (and when the simulation stops); returns the unsubscribe. */
export function onSimFrame(listener: () => void): () => void {
  return subscribe(listener);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * The value of one output (`"block.port"`), or undefined when the simulation is off. A plain value
 * comes back, so the component redraws only when this value changes, not on every frame.
 */
export function useSimValue(key: string): boolean | number | string | undefined {
  return useSyncExternalStore(subscribe, () => current?.ports[key]?.value);
}

/**
 * How often one output (`"block.port"`) flips, in hertz, or undefined when it is not a fast
 * signal. A plain number comes back, so the link redraws only when the rate changes.
 */
export function useSimHz(key: string): number | undefined {
  return useSyncExternalStore(subscribe, () => current?.ports[key]?.hz);
}

/** The latest frame; the component redraws when a new one comes. */
export function useSimFrame(): SimFrame | null {
  return useSyncExternalStore(subscribe, simFrame);
}
