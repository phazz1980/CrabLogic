import { beforeEach, describe, expect, it } from "vitest";
import {
  mockCommand,
  mockLogicView,
  mockProjectTree,
  resetMockLogic,
} from "@/logic/mock";
import { findFocusBlock } from "@/logic/tags";

describe("tags and variables in the mock", () => {
  beforeEach(() => resetMockLogic());

  it("shows the pump example tags: the level tag is not placed, the sensor is", () => {
    const tree = mockProjectTree();
    expect(tree.inputs.find((t) => t.id === "level_low")).toMatchObject({
      kind: "DI",
      pin: "GPIO4",
      placed: false,
      ty: "bool",
    });
    expect(tree.inputs.find((t) => t.id === "sensor")).toMatchObject({ placed: true, ty: "float" });
  });

  it("shows the variables with used, init and retain", () => {
    const tree = mockProjectTree();
    expect(tree.variables.find((v) => v.name === "pump_on")).toMatchObject({
      used: false,
      retain: false,
    });
    expect(tree.variables.find((v) => v.name === "pressure_limit")).toMatchObject({
      used: true,
      init: 2.5,
      retain: true,
    });
  });

  it("place_on_sheet on a placed tag makes a copy: the tree still lists one tag", () => {
    const before = mockLogicView().blocks.length;
    const outcome = mockCommand("place_on_sheet", { id: "sensor", sheet: 1, x: 300, y: 300 });
    const placedId = (outcome.result as { id: string }).id;
    expect(placedId).not.toBe("sensor");
    expect(mockLogicView().blocks.length).toBe(before + 1);
    const tree = mockProjectTree();
    expect(tree.inputs.filter((t) => t.id === "sensor")).toHaveLength(1);
  });

  it("place_on_sheet of an unplaced tag puts its block under the tag's own id", () => {
    const outcome = mockCommand("place_on_sheet", { id: "level_low", sheet: 1, x: 40, y: 200 });
    expect((outcome.result as { id: string }).id).toBe("level_low");
    expect(mockProjectTree().inputs.find((t) => t.id === "level_low")?.placed).toBe(true);
  });

  it("delete_from_sheet of a tag keeps it in the tree with placed=false", () => {
    mockCommand("delete_from_sheet", { id: "pump" });
    const tree = mockProjectTree();
    expect(tree.outputs.find((t) => t.id === "pump")).toMatchObject({ placed: false, ty: "bool" });
    expect(mockLogicView().blocks.some((b) => b.id === "pump")).toBe(false);
  });

  it("set_variable with rename_to changes the name in the tree and on its blocks", () => {
    mockCommand("set_variable", {
      name: "pressure_limit",
      type: "float",
      init: 3,
      description: "Порог",
      retain: false,
      rename_to: "p_limit",
    });
    const tree = mockProjectTree();
    expect(tree.variables.some((v) => v.name === "pressure_limit")).toBe(false);
    expect(tree.variables.find((v) => v.name === "p_limit")).toMatchObject({
      used: true,
      init: 3,
      retain: false,
    });
    const block = mockLogicView().blocks.find((b) => b.id === "get_pressure_limit");
    expect(block?.label).toBe("p_limit");
  });

  it("refuses a variable type that is not in the list", () => {
    expect(() =>
      mockCommand("set_variable", { name: "x1", type: "bogus" }),
    ).toThrow(/тип переменной/);
  });

  it("adds a variable block with a position, found by its variable name", () => {
    const outcome = mockCommand("add_variable_block", {
      var: "pump_on",
      write: true,
      sheet: 1,
      x: 500,
      y: 300,
    });
    const id = (outcome.result as { id: string }).id;
    expect(id).toBe("set_pump_on");
    const view = mockLogicView();
    const block = view.blocks.find((b) => b.id === id);
    expect(block).toMatchObject({ shape: "set", sheet: 1, x: 500, y: 300 });
    expect(mockProjectTree().variables.find((v) => v.name === "pump_on")?.used).toBe(true);
    expect(findFocusBlock(view.blocks, { kind: "var", name: "pump_on" })?.id).toBe(id);
  });

  it("removes a variable together with its blocks", () => {
    mockCommand("remove_variable", { name: "pressure_limit" });
    expect(mockProjectTree().variables.some((v) => v.name === "pressure_limit")).toBe(false);
    expect(mockLogicView().blocks.some((b) => b.id === "get_pressure_limit")).toBe(false);
  });

  it("removes a tag with all its copies", () => {
    mockCommand("place_on_sheet", { id: "sensor", sheet: 2, x: 40, y: 40 });
    mockCommand("remove_tag", { id: "sensor" });
    expect(mockProjectTree().inputs.some((t) => t.id === "sensor")).toBe(false);
    expect(mockLogicView().blocks.some((b) => b.id === "sensor")).toBe(false);
  });

  it("adds a tag from the library: it appears in the tree as placed", () => {
    mockCommand("add_block", { type: "analog_in", sheet: 1, x: 40, y: 300 });
    const added = mockProjectTree().inputs.filter((t) => t.kind === "AI");
    expect(added.some((t) => t.placed)).toBe(true);
  });
});
