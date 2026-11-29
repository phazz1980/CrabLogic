import { describe, expect, it } from "vitest";
import type { ViewPort } from "@/api";
import { blockMenu, LINK_OTHER_SHEET, linkMenu, parseConst, portMenu } from "@/logic/canvasMenu";

const sheet = (number: number, title: string) => ({
  number,
  title,
  name: title,
  comment: "",
  background: false,
  disabled: false,
});
const sheets = [sheet(1, "Насос"), sheet(2, "Аварии")];

const port = (over: Partial<ViewPort>): ViewPort => ({
  name: "in",
  label: "in",
  ty: "bool",
  inverted: false,
  ...over,
});

describe("blockMenu", () => {
  it("offers properties, the other sheets, a new sheet and delete", () => {
    const labels = blockMenu([{ id: "pump", x: 0, y: 0 }], sheets, 1).map((e) => e.label);
    expect(labels).toEqual([
      "Свойства…",
      "Перенести на лист 2. Аварии",
      "Перенести на новый лист 3",
      "Удалить",
    ]);
  });

  it("acts on the whole selection and has no properties then", () => {
    const menu = blockMenu([{ id: "a", x: 10, y: 20 }, { id: "b", x: 30, y: 40 }], sheets, 2);
    expect(menu[0].label).toBe("Перенести на лист 1. Насос");
    expect(menu[0].commands).toEqual([
      ["move_block", { id: "a", x: 10, y: 20, sheet: 1 }],
      ["move_block", { id: "b", x: 30, y: 40, sheet: 1 }],
    ]);
    const del = menu[menu.length - 1];
    expect(del.label).toBe("Удалить (2)");
    expect(del.commands).toEqual([
      ["delete_from_sheet", { id: "a" }],
      ["delete_from_sheet", { id: "b" }],
    ]);
  });
});

describe("linkMenu", () => {
  it("disconnects by the target input", () => {
    expect(linkMenu("pump.in")[0].commands).toEqual([["disconnect", { to: "pump.in" }]]);
  });
});

describe("portMenu", () => {
  it("gives an input a constant and a bool an inversion", () => {
    const labels = portMenu("pump", port({}), "in").map((e) => e.label);
    expect(labels).toEqual(["Задать константу…", "Инвертировать", LINK_OTHER_SHEET]);
  });

  it("removes a constant and the inversion that are set", () => {
    const menu = portMenu("pump", port({ value: "true", inverted: true }), "in");
    expect(menu.map((e) => e.label)).toEqual(["Изменить константу…", "Убрать константу", "Снять инверсию", LINK_OTHER_SHEET]);
    expect(menu[1].commands).toEqual([["set_input_const", { input: "pump.in", value: null }]]);
    expect(menu[2].commands).toEqual([["invert_port", { port: "pump.in", output: false, on: false }]]);
  });

  it("gives a number output only the link to another sheet", () => {
    expect(portMenu("scale", port({ ty: "float", name: "out" }), "out")).toEqual([{ label: LINK_OTHER_SHEET, open: "link" }]);
  });
});

describe("parseConst", () => {
  it("reads values by the input type", () => {
    expect(parseConst("bool", "1")).toBe(true);
    expect(parseConst("bool", "false")).toBe(false);
    expect(parseConst("bool", "2")).toBeUndefined();
    expect(parseConst("int", "5")).toBe(5);
    expect(parseConst("int", "5.5")).toBeUndefined();
    expect(parseConst("float", "2,5")).toBe(2.5);
    expect(parseConst("string", " text ")).toBe(" text ");
    expect(parseConst("any", "5s")).toBe("5s");
    expect(parseConst("any", "3")).toBe(3);
    expect(parseConst("number", "x")).toBeUndefined();
  });
});
