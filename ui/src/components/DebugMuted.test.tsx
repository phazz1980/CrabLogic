import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { DebugMuted, DebugReadPanel } from "./DebugMuted";

describe("inactive debug chrome", () => {
  it("keeps the scroll container mounted and not inert in a readable panel", () => {
    const html = renderToStaticMarkup(
      <DebugReadPanel active><div style={{ overflow: "auto" }}><button data-debug-panel-nav>Expand</button></div></DebugReadPanel>,
    );
    expect(html).toContain("data-debug-read-panel");
    expect(html).toContain("overflow:auto");
    expect(html).toContain("data-debug-panel-nav");
    expect(html).not.toContain("inert=");
  });
  it("is inert and visually marked only while debugging", () => {
    const render = (active: boolean) => renderToStaticMarkup(
      <DebugMuted active={active}><button>Open</button></DebugMuted>,
    );
    expect(render(true)).toContain('inert=""');
    expect(render(true)).toContain("data-debug-muted");
    expect(render(false)).not.toContain("inert=");
    expect(render(false)).not.toContain("data-debug-muted");
  });
});
