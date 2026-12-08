import { describe, expect, it } from "vitest";
import { pageBase } from "./webbase";

describe("page base", () => {
  it("uses the Tauri scheme on Windows and on other systems", () => {
    expect(pageBase(true, "Win32 Mozilla/5.0 (Windows NT 10.0)")).toBe("http://crab.localhost");
    expect(pageBase(true, "Linux x86_64")).toBe("crab://localhost");
    expect(pageBase(true, "MacIntel")).toBe("crab://localhost");
  });

  it("uses the local crablogic-web outside Tauri, whatever the platform", () => {
    expect(pageBase(false, "Win32")).toBe("http://127.0.0.1:8080");
    expect(pageBase(false, "Linux")).toBe("http://127.0.0.1:8080");
  });

  it("uses the same-origin root when running on the demo server", () => {
    expect(pageBase(false, "Linux", true)).toBe("");
    expect(pageBase(false, "Win32", true)).toBe("");
  });
});
