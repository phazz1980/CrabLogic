import { describe, expect, it } from "vitest";
import { shouldAskConsent } from "./telemetry";

describe("shouldAskConsent", () => {
  it("asks only while the answer is unknown", () => {
    expect(shouldAskConsent("unknown")).toBe(true);
    expect(shouldAskConsent("yes")).toBe(false);
    expect(shouldAskConsent("no")).toBe(false);
    expect(shouldAskConsent(null)).toBe(false); // not loaded yet
  });
});
