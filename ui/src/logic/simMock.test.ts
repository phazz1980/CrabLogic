import { afterEach, describe, expect, it, vi } from "vitest";
import type { LogicView, SimFrame, ViewBlock } from "@/api";
import {
  buildSimPorts,
  coerceSimValue,
  editOf,
  estimateHz,
  MockSim,
  mockSimEngine,
  mockSimStop,
  SIM_TICK_MS,
} from "@/logic/simMock";
import { mockLogicView } from "@/logic/mock";

/** A block with one output of the given type, for the cases the pump example does not have. */
function box(id: string, kind: string, outTy: "bool" | "float" | "string", note: string | null = null): ViewBlock {
  return {
    id,
    kind,
    label: id,
    group: "Тест",
    shape: "box",
    sheet: 1,
    x: 0,
    y: 0,
    w: 80,
    h: 40,
    inputs: [],
    outputs: [{ name: "out", label: "out", ty: outTy, inverted: false }],
    note,
  };
}

afterEach(() => {
  mockSimStop();
  vi.useRealTimers();
});

describe("editOf", () => {
  it("gives an analog input a number with ADC bounds and a hint with the pin", () => {
    const block = box("sensor", "analog_in", "bool", "GPIO34");
    expect(editOf(block, block.outputs[0])).toEqual({
      edit: "number",
      min: 0,
      max: 4095,
      int: true,
      hint: "Пин 34: отсчёты АЦП",
    });
  });

  it("gives a digital input and a variable read the edit of their type", () => {
    expect(editOf(box("di", "digital_in", "bool"), box("di", "digital_in", "bool").outputs[0])).toEqual({
      edit: "bool",
    });
    const get = box("get_x", "var_get", "string");
    expect(editOf(get, get.outputs[0])).toEqual({ edit: "text" });
    const num = box("get_y", "var_get", "bool");
    num.outputs[0].ty = "float";
    expect(editOf(num, num.outputs[0])).toEqual({ edit: "number" });
  });

  it("gives null for a computed block", () => {
    const block = box("low", "compare", "bool");
    expect(editOf(block, block.outputs[0])).toBeNull();
  });
});

describe("buildSimPorts", () => {
  it("builds every output of the mock logic as block.port", () => {
    const ports = buildSimPorts(mockLogicView());
    expect(Object.keys(ports)).toContain("sensor.out");
    expect(Object.keys(ports)).toContain("pressure.out");
    expect(Object.keys(ports)).toContain("delay.out");
    // The pump's output block has no outputs, so it adds no port.
    expect(Object.keys(ports).some((k) => k.startsWith("pump."))).toBe(false);
  });

  it("gives the analog input of the mock its pin hint and ADC bounds", () => {
    const sensor = buildSimPorts(mockLogicView())["sensor.out"];
    expect(sensor).toMatchObject({
      value: 0,
      edit: "number",
      min: 0,
      max: 4095,
      int: true,
      hint: "Пин 34: отсчёты АЦП",
    });
  });

  it("gives a computed output no edit field at all", () => {
    const delay = buildSimPorts(mockLogicView())["delay.out"];
    expect(delay).toEqual({ value: false });
    expect("edit" in delay).toBe(false);
    expect("hint" in delay).toBe(false);
  });

  it("gives a variable read a value of its type by default", () => {
    const get = buildSimPorts(mockLogicView())["get_pressure_limit.out"];
    expect(get).toEqual({ value: 0, edit: "number" });
  });

  it("keeps a value set by hand when the ports are rebuilt", () => {
    const first = buildSimPorts(mockLogicView());
    first["sensor.out"].value = 1200;
    const again = buildSimPorts(mockLogicView(), first);
    expect(again["sensor.out"].value).toBe(1200);
  });
});

describe("coerceSimValue", () => {
  it("rejects a text for a number and clamps a number", () => {
    const port = { value: 0, edit: "number" as const, min: 0, max: 10, int: true };
    expect(() => coerceSimValue(port, "5")).toThrow("Нужно число");
    expect(coerceSimValue(port, 50)).toBe(10);
  });

  it("rejects a number for a bool", () => {
    expect(() => coerceSimValue({ value: false, edit: "bool" }, 1)).toThrow();
  });
});

describe("MockSim", () => {
  function engine(view: LogicView = mockLogicView()): { sim: MockSim; frames: SimFrame[] } {
    const frames: SimFrame[] = [];
    return { sim: new MockSim(view, (f) => frames.push(f)), frames };
  }

  it("sets a hand-set port and rejects a computed one", () => {
    const { sim } = engine();
    sim.set("sensor.out", 2048);
    expect(sim.frame().ports["sensor.out"].value).toBe(2048);
    expect(() => sim.set("delay.out", true)).toThrow(
      "выход «delay.out» вычисляется схемой, задать его нельзя",
    );
  });

  it("clamps a number set by hand to the port bounds", () => {
    const { sim } = engine();
    sim.set("sensor.out", 9000);
    expect(sim.frame().ports["sensor.out"].value).toBe(4095);
  });

  it("rejects a port that the logic does not have", () => {
    const { sim } = engine();
    expect(() => sim.set("nope.out", 1)).toThrow("не найден");
  });

  it("steps time by the given milliseconds and by 100 without them", () => {
    const { sim } = engine();
    sim.control("step", 250);
    expect(sim.frame().time_ms).toBe(250);
    sim.control("step");
    expect(sim.frame().time_ms).toBe(250 + 100);
  });

  it("resets the time to zero", () => {
    const { sim } = engine();
    sim.control("step", 500);
    sim.control("reset");
    expect(sim.frame().time_ms).toBe(0);
  });

  it("advances time by one tick times the speed on each tick", () => {
    const { sim } = engine();
    sim.setSpeed(10);
    sim.tick();
    expect(sim.frame().time_ms).toBe(SIM_TICK_MS * 10);
    expect(sim.frame().speed).toBe(10);
  });

  it("refuses a speed that is not positive", () => {
    const { sim } = engine();
    expect(() => sim.setSpeed(0)).toThrow();
  });

  it("runs on a timer until paused", () => {
    vi.useFakeTimers();
    const { sim, frames } = engine();
    sim.control("run");
    vi.advanceTimersByTime(SIM_TICK_MS * 3);
    expect(sim.frame().time_ms).toBe(SIM_TICK_MS * 3);
    expect(sim.frame().running).toBe(true);
    sim.control("pause");
    vi.advanceTimersByTime(500);
    expect(sim.frame().time_ms).toBe(SIM_TICK_MS * 3);
    expect(frames[frames.length - 1].running).toBe(false);
    sim.dispose();
  });

  it("keeps the values set by hand when the logic is synced", () => {
    const { sim } = engine();
    sim.set("sensor.out", 1000);
    sim.sync(mockLogicView());
    expect(sim.frame().ports["sensor.out"].value).toBe(1000);
  });

  it("sends a frame after each command", () => {
    const { sim, frames } = engine();
    sim.control("step", 100);
    sim.set("sensor.out", 5);
    expect(frames).toHaveLength(2);
  });

  it("keeps only the last 50 notes", () => {
    const { sim } = engine();
    for (let i = 0; i < 60; i += 1) sim.note(`n${i}`);
    const notes = sim.frame().notes;
    expect(notes).toHaveLength(50);
    expect(notes[notes.length - 1]).toBe("n59");
  });
});

describe("mock engine", () => {
  it("is not running until it is started and stops cleanly", () => {
    mockSimStop();
    expect(() => mockSimEngine()).toThrow("Симуляция не запущена");
  });
});

describe("estimateHz", () => {
  const every = (n: number, gap: number, from = 0) => Array.from({ length: n }, (_, i) => from + i * gap);

  it("gives the rate of a signal that flips every 20 ms", () => {
    expect(estimateHz(every(10, 20, 1000), 1180, 264)).toBe(25);
  });

  it("needs four flips in the window", () => {
    expect(estimateHz(every(3, 20, 1000), 1040, 264)).toBeUndefined();
  });

  it("drops flips older than the window", () => {
    expect(estimateHz(every(10, 20, 0), 2000, 264)).toBeUndefined();
  });
});
