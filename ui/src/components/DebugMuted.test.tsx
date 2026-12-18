import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { DebugMuted, DebugReadPanel } from "./DebugMuted";
import { DiagnosticsWindow } from "./DiagnosticsWindow";
import { ValuesWindow } from "./ValuesWindow";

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
  it("keeps debug dialogs opaque, scrollable and navigable without opting other actions into navigation", () => {
    const dialogs = renderToStaticMarkup(
      <>
      <DebugReadPanel active dim={false}>
        <DiagnosticsWindow diag={null} onClose={() => {}} onError={() => {}} />
      </DebugReadPanel>
      <ValuesWindow values={[]} texts={[]} online={false} onClose={() => {}} onError={() => {}} />
      </>,
    );
    expect(dialogs).toContain('data-debug-read-panel="undimmed"');
    expect(dialogs).not.toContain("inert=");
    expect(dialogs.match(/role="dialog"/g)).toHaveLength(2);
    expect(dialogs.match(/overflow-auto/g)).toHaveLength(2);
    expect(dialogs.match(/data-debug-panel-nav/g)).toHaveLength(2);
    expect(dialogs.match(/aria-label="Закрыть"/g)).toHaveLength(2);
    const ordinary = renderToStaticMarkup(<DebugReadPanel active>Panel</DebugReadPanel>);
    expect(ordinary).toContain('data-debug-read-panel=""');
    expect(ordinary).not.toContain("undimmed");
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
