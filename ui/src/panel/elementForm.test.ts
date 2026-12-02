import { describe, expect, it } from "vitest";
import {
  buildSavePayload,
  dropPinAt,
  elementFormFromInfo,
  MAX_CELLS,
  MIN_COLS,
  MIN_ROWS,
  nearestBorderCell,
  newElementForm,
  removePin,
  resizeForm,
  setPowerPhases,
  turnSvg,
  type ElementInfo,
} from "./elementForm";

describe("elementForm", () => {
  it("creates a default new element and round-trips ElementInfo", () => {
    const fresh = newElementForm();
    expect(fresh.id).toBeNull();
    expect(fresh.cols).toBe(6);
    expect(fresh.rows).toBe(4);
    expect(fresh.pins).toHaveLength(2);

    const info: ElementInfo = {
      id: "thermo",
      name: "Термостат",
      prefix: "A",
      cols: 5,
      rows: 3,
      pins: [{ side: "bottom", cell: 2, kind: "bus", name: "A", caption: "RS-485" }],
      fields: [{ name: "article", caption: "Артикул" }],
      svg: "<svg></svg>",
      svg_at: { x: 1, y: 1, w: 3, h: 1, angle: 90 },
      frameless: true,
      removable: true,
    };
    const loaded = elementFormFromInfo(info);
    expect(loaded.id).toBe("thermo");
    expect(loaded.pins[0]?.kind).toBe("bus");
    expect(loaded.svgAt.angle).toBe(90);
    expect(loaded.frameless).toBe(true);
  });

  it("places, moves, and removes pins while respecting occupied cells", () => {
    let form = newElementForm();
    const occupied = dropPinAt(form, "top", 0, "common");
    expect(occupied.moved).toBe(false);
    expect(occupied.form.pins).toHaveLength(2);

    const added = dropPinAt(form, "bottom", 2, "bus");
    expect(added.moved).toBe(true);
    expect(added.selected).toBe(2);
    expect(added.form.pins[2]?.name).toBe("1");

    const moved = dropPinAt(added.form, "left", 1, "bus", 2);
    expect(moved.moved).toBe(true);
    expect(moved.form.pins[2]?.side).toBe("left");
    expect(moved.form.pins[2]?.cell).toBe(1);

    form = removePin(moved.form, 2);
    expect(form.pins).toHaveLength(2);
  });

  it("clamps box size and drops out-of-range pins on resize", () => {
    let form = newElementForm();
    form = dropPinAt(form, "top", 5, "common").form;
    const shrunk = resizeForm(form, 1, 1);
    expect(shrunk.cols).toBe(MIN_COLS);
    expect(shrunk.rows).toBe(MIN_ROWS);
    expect(shrunk.pins.some((p) => p.cell >= MIN_COLS)).toBe(false);

    const maxed = resizeForm(form, 100, 100);
    expect(maxed.cols).toBe(MAX_CELLS);
    expect(maxed.rows).toBe(MAX_CELLS);
  });

  it("maps coordinates to nearest border cell on all 4 sides", () => {
    expect(nearestBorderCell(6, 4, 2.3, 0.1)).toEqual({ side: "top", cell: 2 });
    expect(nearestBorderCell(6, 4, 4.8, 3.9)).toEqual({ side: "bottom", cell: 4 });
    expect(nearestBorderCell(6, 4, 0.1, 2.2)).toEqual({ side: "left", cell: 2 });
    expect(nearestBorderCell(6, 4, 5.9, 1.4)).toEqual({ side: "right", cell: 1 });
  });

  it("rotates SVG and builds save_panel_element payload", () => {
    const form = newElementForm();
    form.name = "  Реле  ";
    form.fields = [
      { name: " article ", caption: " Артикул " },
      { name: "   ", caption: "пустое" },
    ];
    form.svgAt = turnSvg(form.svgAt);
    expect(form.svgAt.angle).toBe(90);

    const noSvgPayload = buildSavePayload(form);
    expect(noSvgPayload.name).toBe("Реле");
    expect(noSvgPayload.fields).toEqual([{ name: "article", caption: "Артикул" }]);
    expect(noSvgPayload.svg_at).toBeUndefined();

    form.svg = "<svg viewBox='0 0 10 10'/>";
    const withSvgPayload = buildSavePayload(form);
    expect(withSvgPayload.svg_at).toEqual({ x: 1, y: 1, w: 4, h: 2, angle: 90 });
  });

  it("configures power phases and generates corresponding top power pins", () => {
    let form = newElementForm();
    form.name = "Модуль";
    expect(form.powerPhases).toBeNull();

    form = setPowerPhases(form, 3);
    expect(form.powerPhases).toBe(3);
    expect(form.pins.map((p) => p.name)).toEqual(["L1", "L2", "L3", "N"]);
    expect(buildSavePayload(form).power_phases).toBe(3);

    form = setPowerPhases(form, 2);
    expect(form.powerPhases).toBe(2);
    expect(form.pins.map((p) => p.name)).toEqual(["L1", "L2", "N"]);

    form = setPowerPhases(form, null);
    expect(form.powerPhases).toBeNull();
    expect(form.pins.map((p) => p.name)).toEqual(["L1", "L2", "N"]);
  });
});
