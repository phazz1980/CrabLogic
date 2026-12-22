import { describe, expect, it } from "vitest";
import type { SimPort } from "../api";
import {
  formatSimLabel,
  formatSimValue,
  groupSimPorts,
  sameSimPorts,
  normalizeSimNumber,
  normalizeStepMs,
  simEdgeLook,
  simHzTitle,
  simPortsOfBlock,
  sameSimPort,
} from "./simFormat";

describe("formatSimValue", () => {
  it("shows a bool as 1 or 0", () => {
    expect(formatSimValue(true)).toBe("1");
    expect(formatSimValue(false)).toBe("0");
  });

  it("shows whole numbers as they are", () => {
    expect(formatSimValue(0)).toBe("0");
    expect(formatSimValue(4095)).toBe("4095");
  });

  it("keeps up to three decimals and trims the zeros", () => {
    expect(formatSimValue(2.5)).toBe("2.5");
    expect(formatSimValue(3.14159)).toBe("3.142");
    expect(formatSimValue(10.1)).toBe("10.1");
    expect(formatSimValue(2.0004)).toBe("2");
    expect(formatSimValue(100.5)).toBe("100.5");
  });

  it("does not show a negative zero", () => {
    expect(formatSimValue(-0.0001)).toBe("0");
  });

  it("shows a short text unchanged", () => {
    expect(formatSimValue("вкл")).toBe("вкл");
    expect(formatSimValue("")).toBe("");
  });

  it("cuts a long text to 16 characters with an ellipsis", () => {
    const text = "0123456789abcdefGHIJ";
    expect(formatSimValue(text)).toBe("0123456789abcdef…");
  });

  it("keeps a text of exactly 16 characters whole", () => {
    expect(formatSimValue("0123456789abcdef")).toBe("0123456789abcdef");
  });
});

describe("normalizeSimNumber", () => {
  it("rounds a whole port", () => {
    expect(normalizeSimNumber(2.6, { int: true })).toBe(3);
    expect(normalizeSimNumber(2.4, { int: true })).toBe(2);
  });

  it("keeps the fraction of a number port", () => {
    expect(normalizeSimNumber(1.25, {})).toBe(1.25);
  });

  it("clamps to min and max", () => {
    expect(normalizeSimNumber(5000, { min: 0, max: 4095, int: true })).toBe(4095);
    expect(normalizeSimNumber(-5, { min: 0, max: 4095, int: true })).toBe(0);
    expect(normalizeSimNumber(7, { min: 0, max: 4095 })).toBe(7);
  });
});

describe("normalizeStepMs", () => {
  it("keeps a step in range and whole", () => {
    expect(normalizeStepMs(250.4)).toBe(250);
    expect(normalizeStepMs(1)).toBe(1);
  });

  it("clamps to 1..60000", () => {
    expect(normalizeStepMs(0)).toBe(1);
    expect(normalizeStepMs(-20)).toBe(1);
    expect(normalizeStepMs(100000)).toBe(60000);
  });

  it("gives the default for a value that is not a number", () => {
    expect(normalizeStepMs(Number.NaN)).toBe(100);
  });
});

describe("simPortsOfBlock", () => {
  const ports: Record<string, SimPort> = {
    "pressure.out": { value: 1.5 },
    "pressure2.out": { value: 9 },
    "sensor.out": { value: 0, edit: "number" },
  };

  it("takes only the ports of that block, keyed by port name", () => {
    expect(simPortsOfBlock(ports, "pressure")).toEqual({ out: { value: 1.5 } });
  });

  it("gives an empty record for a block without outputs in the frame", () => {
    expect(simPortsOfBlock(ports, "missing")).toEqual({});
  });
});

describe("simEdgeLook", () => {
  it("makes a true bool link thick and full", () => {
    expect(simEdgeLook({ value: true })).toEqual({ width: 3, opacity: 1, flow: false });
  });

  it("makes a false bool link thin and faded", () => {
    expect(simEdgeLook({ value: false }).width).toBe(1.5);
    expect(simEdgeLook({ value: false }).opacity).toBeLessThan(1);
  });

  it("keeps the normal look for a number link and for an unknown source", () => {
    expect(simEdgeLook({ value: 4 })).toEqual({ width: 1.5, opacity: 1, flow: false });
    expect(simEdgeLook(undefined)).toEqual({ width: 1.5, opacity: 1, flow: false });
  });

  it("runs a fast bool link as a dash of a steady width, whatever its value", () => {
    expect(simEdgeLook({ value: true, hz: 25 })).toEqual({ width: 2, opacity: 1, flow: true });
    expect(simEdgeLook({ value: false, hz: 25 })).toEqual({ width: 2, opacity: 1, flow: true });
  });
});

describe("frame diff", () => {
  const port = (value: boolean | number | string, edit?: "bool" | "number" | "text") =>
    edit ? { value, edit } : { value };

  it("groups ports by block in one pass", () => {
    const byBlock = groupSimPorts({ "a.out": port(true), "a.q": port(1), "b.out": port("x"), bad: port(0) });
    expect([...byBlock.keys()]).toEqual(["a", "b"]);
    expect(byBlock.get("a")).toEqual({ out: port(true), q: port(1) });
  });

  it("treats equal values as the same, so the node keeps its object", () => {
    expect(sameSimPorts({ out: port(1, "number") }, { out: port(1, "number") })).toBe(true);
    expect(sameSimPorts({ out: port(1) }, { out: port(2) })).toBe(false);
    expect(sameSimPorts({ out: port(true) }, { out: port(true, "bool") })).toBe(false);
    expect(sameSimPorts({ out: port(1) }, { out: port(1), q: port(0) })).toBe(false);
    expect(sameSimPorts(undefined, undefined)).toBe(true);
    expect(sameSimPorts(undefined, {})).toBe(false);
  });
});

describe("fast signal", () => {
  it("shows frequency directly on the signal once measured", () => {
    expect(formatSimLabel({ value: true, hz: 25 })).toBe("≈25 Гц");
    expect(formatSimLabel({ value: false, changing: true })).toBe("≈");
    expect(formatSimLabel({ value: false })).toBe("0");
    expect(simHzTitle(25)).toBe("≈25 Гц");
  });

  it("counts a changed rate as a different port", () => {
    expect(sameSimPort({ value: true, hz: 25 }, { value: true, hz: 25 })).toBe(true);
    expect(sameSimPort({ value: true, hz: 25 }, { value: true, hz: 10 })).toBe(false);
    expect(sameSimPort({ value: true, hz: 25 }, { value: true })).toBe(false);
  });
});
