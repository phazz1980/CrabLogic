import { describe, expect, it } from "vitest";
import { CRAB_ALLOWED_WIDGETS, WEB_WIDGET_BLOCKS, webWidgetDocs, widgetHelpType } from "./webWidgetHelp";

const definitions = import.meta.glob<string>("../../../library/web_*/block.toml", { query: "?raw", import: "default", eager: true });

describe("web widget documentation", () => {
  it("uses a distinct non-empty catalog document for every allowed type, including the decorations", () => {
    expect(CRAB_ALLOWED_WIDGETS).toHaveLength(18);
    expect(new Set(Object.values(WEB_WIDGET_BLOCKS)).size).toBe(18);
    const docs = CRAB_ALLOWED_WIDGETS.map(type => {
      const block = WEB_WIDGET_BLOCKS[type];
      const definition = definitions["../../../library/" + block + "/block.toml"];
      expect(definition?.match(/^type = "([^"]+)"/m)?.[1], type).toBe(block);
      const markdown = webWidgetDocs(type);
      expect(markdown, type).toMatch(/^#\s+[^\n]+/m);
      return markdown;
    });
    expect(new Set(docs).size).toBe(18);
    expect(WEB_WIDGET_BLOCKS).toMatchObject({lamp:"web_led", number:"web_value", setpoint:"web_input", trend:"web_chart", shape:"web_shape"});
    expect(webWidgetDocs("web_ui")).toBeUndefined();
  });

  it("rejects unknown or prototype-valued messages but accepts close", () => {
    for (const type of ["__proto__", "constructor", "../lamp", {}, [], 0, undefined]) expect(widgetHelpType(type)).toBeUndefined();
    expect(widgetHelpType("icon")).toBe("icon");
    expect(widgetHelpType(null)).toBeNull();
  });
});
