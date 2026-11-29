import { describe, expect, it } from "vitest";
import { parseItems, parseScalar, scalarText, structCaption } from "@/logic/arrays";

describe("array and structure values", () => {
  it("reads a value by the element type", () => {
    expect(parseScalar("bool", "1")).toBe(true);
    expect(parseScalar("bool", "2")).toBeUndefined();
    expect(parseScalar("int", "-3")).toBe(-3);
    expect(parseScalar("int", "1.5")).toBeUndefined();
    expect(parseScalar("byte", "255")).toBe(255);
    expect(parseScalar("byte", "256")).toBeUndefined();
    expect(parseScalar("float", "2,5")).toBe(2.5);
    expect(parseScalar("string", " a ")).toBe(" a ");
  });

  it("reads initial values one per line and names a bad line", () => {
    expect(parseItems("float", "1\n2.5\n\n")).toEqual([1, 2.5]);
    expect(parseItems("int", "1\nx")).toEqual({ badLine: 2 });
    expect(parseItems("int", "")).toEqual([]);
  });

  it("shows values and structures as egui does", () => {
    expect(scalarText(true)).toBe("1");
    expect(scalarText(undefined)).toBe("");
    expect(structCaption({ name: "recipe", field: [{ name: "temp", type: "float" }, { name: "fan", type: "bool" }] })).toBe(
      "recipe {temp: float, fan: bool}",
    );
    expect(structCaption({ name: "empty" })).toBe("empty {}");
  });
});
