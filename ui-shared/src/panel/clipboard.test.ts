import { describe, expect, it } from "vitest";
import { copyTargets } from "./clipboard";

describe("copyTargets", () => {
  it("a selected device is copied alone", () => {
    expect(copyTargets({ kind: "device", id: "K1" }, null)).toEqual(["K1"]);
  });

  it("a selected part copies its device", () => {
    expect(copyTargets({ kind: "device", id: "K1/coil" }, null)).toEqual(["K1"]);
  });

  it("a group copies its devices without duplicates or empty ids", () => {
    const group = { devices: ["K1", "K1/table", "", "QF1"], wires: ["K1:2>M1:L1"] };
    expect(copyTargets(null, group)).toEqual(["K1", "QF1"]);
  });

  it("a group of wires only copies nothing", () => {
    expect(copyTargets(null, { devices: [], wires: ["K1:2>M1:L1"] })).toEqual([]);
  });

  it("a wire, a label, a text or nothing copies nothing", () => {
    expect(copyTargets({ kind: "wire", key: "K1:2>M1:L1" }, null)).toEqual([]);
    expect(copyTargets({ kind: "label", key: "label:L1" }, null)).toEqual([]);
    expect(copyTargets({ kind: "text", id: 1 }, null)).toEqual([]);
    expect(copyTargets(null, null)).toEqual([]);
  });
});
