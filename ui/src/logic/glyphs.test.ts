import { describe, expect, it } from "vitest";
import { FALLBACK_GLYPH, glyphFor } from "@/logic/glyphs";
import { mockLibrary } from "@/logic/mock";

describe("library icons", () => {
  it("gives every mock library kind an icon of its own, not the group fallback", () => {
    const missing = mockLibrary()
      .filter((item) => {
        const glyph = glyphFor(item.type, item.group);
        return JSON.stringify(glyph) === JSON.stringify(FALLBACK_GLYPH);
      })
      .map((item) => item.type);
    expect(missing).toEqual([]);
  });

  it("gives a block of the user the icon of its group", () => {
    expect(glyphFor("my_block", "Таймеры")).toEqual({ kind: "text", text: "T" });
    expect(glyphFor("my_block", "что-то")).toEqual(FALLBACK_GLYPH);
  });

  it("keeps the special drawings of the editor", () => {
    expect(glyphFor("not", "Базовые элементы")).toEqual({ kind: "not" });
    expect(glyphFor("rising_edge", "Триггеры")).toEqual({ kind: "edge", edge: "rising" });
    expect(glyphFor("ds18b20", "Датчики")).toEqual({ kind: "thermo" });
    expect(glyphFor("wifi", "Радио")).toEqual({ kind: "icon", icon: "wifi" });
    expect(glyphFor("array_get_int", "Массивы")).toEqual({ kind: "text", text: "[i]" });
  });
});
