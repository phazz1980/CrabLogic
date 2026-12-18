import { afterEach, describe, expect, it, vi } from "vitest";
import { isSkippedUpdate, skipUpdate } from "./updateSkip";

describe("skipped update releases", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("remembers exact releases across windows without suppressing a newer one", () => {
    const values = new Map<string, string>();
    const localStorage = { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => values.set(key, value) };
    vi.stubGlobal("window", { localStorage });
    skipUpdate("2.9.4");

    vi.stubGlobal("window", { localStorage });
    expect(isSkippedUpdate("2.9.4")).toBe(true);
    expect(isSkippedUpdate("2.9.5")).toBe(false);
    expect(isSkippedUpdate("2.9.40")).toBe(false);
    skipUpdate("2.9.5");
    expect(isSkippedUpdate("2.9.4")).toBe(true);
    expect(isSkippedUpdate("2.9.5")).toBe(true);
    expect(isSkippedUpdate("2.9.6")).toBe(false);
  });

  it("allows checks when persistent storage is blocked", () => {
    vi.stubGlobal("window", {
      get localStorage(): never { throw new Error("storage blocked"); },
    });
    expect(() => skipUpdate("2.9.4")).not.toThrow();
    expect(isSkippedUpdate("2.9.4")).toBe(false);
  });
});
