import { describe, expect, it } from "vitest";
import type { DebugValue } from "@crab/shared/api";
import { parseNumber, valueText } from "./ValuesWindow";

const row = (patch: Partial<DebugValue>): DebugValue => ({
  index: 0,
  group: "vars",
  label: "x",
  ty: "int",
  value: null,
  forced: false,
  can_set: true,
  ...patch,
});

describe("valueText", () => {
  it("shows a dash while the board has not told the value", () => {
    expect(valueText(row({ value: null }))).toBe("—");
  });
  it("shows a bool as 1 or 0 and a number as it is", () => {
    expect(valueText(row({ ty: "bool", value: true }))).toBe("1");
    expect(valueText(row({ ty: "bool", value: false }))).toBe("0");
    expect(valueText(row({ ty: "float", value: 2.5 }))).toBe("2.5");
  });
});

describe("parseNumber", () => {
  it("takes a comma as the decimal mark and rounds an int", () => {
    expect(parseNumber("2,5", "float")).toBe(2.5);
    expect(parseNumber("2.6", "int")).toBe(3);
  });
  it("refuses an empty or non-numeric field", () => {
    expect(parseNumber("", "int")).toBeNull();
    expect(parseNumber(" ", "float")).toBeNull();
    expect(parseNumber("abc", "float")).toBeNull();
  });
});
