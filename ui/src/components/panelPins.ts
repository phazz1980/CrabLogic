import { useCallback, useState } from "react";

/** localStorage keys of the pin state of each side panel. */
export const PIN_KEYS = {
  left: "crablogic.panels.left.pinned",
  right: "crablogic.panels.right.pinned",
} as const;

export type PanelSideName = keyof typeof PIN_KEYS;

/** The subset of Storage that the pin state uses; a test can pass any object. */
export type PinStorage = Pick<Storage, "getItem" | "setItem">;

/** Storage of the browser, or null when it cannot be reached (blocked or disabled). */
function browserStorage(): PinStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/** Reads the pin state; panels are pinned by default, and any failure gives the default. */
export function readPinned(storage: PinStorage | null, key: string): boolean {
  try {
    return storage?.getItem(key) !== "false";
  } catch {
    return true;
  }
}

/** Stores the pin state; a storage that refuses the write is ignored. */
export function writePinned(storage: PinStorage | null, key: string, pinned: boolean): void {
  try {
    storage?.setItem(key, pinned ? "true" : "false");
  } catch {
    // The state still applies for this session.
  }
}

/** Pin state of both side panels, remembered in localStorage. */
export function usePanelPins() {
  const [leftPinned, setLeft] = useState(() => readPinned(browserStorage(), PIN_KEYS.left));
  const [rightPinned, setRight] = useState(() => readPinned(browserStorage(), PIN_KEYS.right));

  const setLeftPinned = useCallback((pinned: boolean) => {
    writePinned(browserStorage(), PIN_KEYS.left, pinned);
    setLeft(pinned);
  }, []);

  const setRightPinned = useCallback((pinned: boolean) => {
    writePinned(browserStorage(), PIN_KEYS.right, pinned);
    setRight(pinned);
  }, []);

  return { leftPinned, rightPinned, setLeftPinned, setRightPinned };
}
