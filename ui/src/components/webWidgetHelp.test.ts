import { describe, expect, it } from "vitest";
import { CRAB_ALLOWED_WIDGETS, WEB_WIDGET_BLOCKS } from "./webWidgetHelp";

const definitions = import.meta.glob<string>("../../../library/web_*/block.toml", { query: "?raw", import: "default", eager: true });
const blockDocs = import.meta.glob<string>("../../../library/web_*/docs.md", { query: "?raw", import: "default", eager: true });

describe("web widget documentation", () => {
  it("uses a distinct non-empty catalog document for every allowed type, including the decorations", () => {
    expect(CRAB_ALLOWED_WIDGETS).toHaveLength(19);
    expect(new Set(Object.values(WEB_WIDGET_BLOCKS)).size).toBe(19);
    const docs = CRAB_ALLOWED_WIDGETS.map(type => {
      const block = WEB_WIDGET_BLOCKS[type];
      const definition = definitions["../../../library/" + block + "/block.toml"];
      expect(definition?.match(/^type = "([^"]+)"/m)?.[1], type).toBe(block);
      const markdown = blockDocs["../../../library/" + block + "/docs.md"];
      expect(markdown, type).toMatch(/^#\s+[^\n]+/m);
      return markdown;
    });
    expect(new Set(docs).size).toBe(19);
    expect(WEB_WIDGET_BLOCKS).toMatchObject({lamp:"web_led", number:"web_value", setpoint:"web_input", trend:"web_chart", shape:"web_shape"});
  });

});
