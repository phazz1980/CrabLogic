import { describe, expect, it } from "vitest";
import { PIN_KEYS, readPinned, writePinned, type PinStorage } from "@/components/panelPins";

/** An in-memory storage. */
function memoryStorage(): PinStorage & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => {
      data.set(key, value);
    },
  };
}

/** A storage whose every access throws, as when site data is blocked. */
const throwingStorage: PinStorage = {
  getItem: () => {
    throw new Error("blocked");
  },
  setItem: () => {
    throw new Error("blocked");
  },
};

describe("pin storage", () => {
  it("panels are pinned by default", () => {
    expect(readPinned(memoryStorage(), PIN_KEYS.left)).toBe(true);
    expect(readPinned(memoryStorage(), PIN_KEYS.right)).toBe(true);
  });

  it("a written state is read back for the same key only", () => {
    const storage = memoryStorage();
    writePinned(storage, PIN_KEYS.left, false);
    expect(readPinned(storage, PIN_KEYS.left)).toBe(false);
    expect(readPinned(storage, PIN_KEYS.right)).toBe(true);

    writePinned(storage, PIN_KEYS.left, true);
    expect(readPinned(storage, PIN_KEYS.left)).toBe(true);
  });

  it("uses the documented keys", () => {
    const storage = memoryStorage();
    writePinned(storage, PIN_KEYS.left, false);
    writePinned(storage, PIN_KEYS.right, false);
    expect([...storage.data.keys()].sort()).toEqual([
      "crablogic.panels.left.pinned",
      "crablogic.panels.right.pinned",
    ]);
  });

  it("a throwing storage gives the default and does not throw on write", () => {
    expect(readPinned(throwingStorage, PIN_KEYS.left)).toBe(true);
    expect(() => writePinned(throwingStorage, PIN_KEYS.left, false)).not.toThrow();
  });

  it("no storage at all gives the default", () => {
    expect(readPinned(null, PIN_KEYS.right)).toBe(true);
    expect(() => writePinned(null, PIN_KEYS.right, false)).not.toThrow();
  });
});
