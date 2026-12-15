import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { NetworkTree } from "./NetworkTree";

describe("web controls", () => {
  const render = (on: boolean) => renderToStaticMarkup(<NetworkTree
    network={{ services: [{ kind: "web_ui", title: "Web interface", id: on ? "ui" : null, on, placed: false, pullable: false }, { kind: "mqtt", title: "MQTT", id: "mqtt", on: true, placed: false, pullable: false }], topics: [], pages: [] }}
    webControls={<span>Web widgets</span>}
    onFind={() => {}} onSettings={() => {}} onMenu={() => {}} onReload={async () => {}} onNotice={() => {}} onError={() => {}}
  />);
  it("places web controls under the enabled web switch and hides them when disabled", () => {
    const enabled = render(true);
    expect(enabled.indexOf("Web widgets")).toBeGreaterThan(enabled.indexOf("Web interface"));
    expect(enabled.indexOf("Web widgets")).toBeLessThan(enabled.indexOf("MQTT"));
    expect(render(false)).not.toContain("Web widgets");
  });
});
