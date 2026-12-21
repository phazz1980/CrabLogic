import { describe, expect, it } from "vitest";
import type { DebugFrame } from "./api";
import { debugToSimFrame } from "./debugFrame";

const frame: DebugFrame = {
  connected: true,
  online: true,
  status: "на связи",
  needs_password: false,
  stale: false,
  diag: null,
  values: [],
  texts: [],
  forced: 1,
  address: null,
  ports: {
    "pump.run": { value: true, forced: true },
    "tank.level": { value: 42, forced: false },
    "label.text": { value: "ok", forced: false },
    "bad.obj": { value: { a: 1 }, forced: false },
  },
};

describe("debugToSimFrame", () => {
  it("maps live ports to simulation ports with their edit kind", () => {
    const sim = debugToSimFrame(frame);
    expect(sim.running).toBe(true);
    expect(sim.ports["pump.run"]).toEqual({ value: true, edit: "bool", forced: true, hint: "Форсировано вручную" });
    expect(sim.ports["tank.level"]).toEqual({ value: 42, edit: "number" });
    expect(sim.ports["label.text"]).toEqual({ value: "ok" });
  });

  it("marks forced zero and clears the flag on release even at the same value", () => {
    const port = (forced: boolean) => debugToSimFrame({
      ...frame, ports: { "tank.level": { value: 0, forced } },
    }).ports["tank.level"];
    expect(port(true).forced).toBe(true);
    expect(port(false).forced).toBeFalsy();
  });

  it("skips values that are neither bool, number nor text", () => {
    expect(debugToSimFrame(frame).ports["bad.obj"]).toBeUndefined();
  });

  it("gives an empty frame when nothing is connected to report", () => {
    const sim = debugToSimFrame({ ...frame, connected: false, ports: {} });
    expect(sim.ports).toEqual({});
  });
});
