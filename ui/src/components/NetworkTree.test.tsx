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

describe("Sparkplug under MQTT", () => {
  const render = (on: boolean) => renderToStaticMarkup(<NetworkTree
    network={{
      services: [{ kind: "wifi", title: "Wi-Fi", id: "wifi", on: true, placed: false, pullable: true },
        { kind: "mqtt", title: "MQTT", id: on ? "mqtt" : null, on, placed: false, pullable: false }],
      topics: [],
      sparkplug: [
        { kind: "sparkplug_node", id: "node", caption: "Plant", placed: true },
        { kind: "sparkplug_metric", id: "temp", caption: "Temperature", placed: false },
        { kind: "sparkplug_command", id: "command", caption: "Setpoint", placed: true },
      ],
      pages: [],
    }}
    onFind={() => {}} onSettings={() => {}} onMenu={() => {}} onReload={async () => {}} onNotice={() => {}} onError={() => {}}
  />);
  it("shows the add button and draggable blocks beneath subscriptions only while MQTT is enabled", () => {
    const enabled = render(true);
    expect(enabled.indexOf("Добавить блок Sparkplug B")).toBeGreaterThan(enabled.indexOf("Подписки"));
    expect(enabled).toContain("Sparkplug B узел: Plant (node)");
    expect(enabled).toContain("Sparkplug метрика: Temperature (temp)");
    expect(enabled).toContain("Sparkplug команда: Setpoint (command)");
    expect(enabled).toMatch(/draggable="true"[^>]*>[^>]*<[^>]*>Sparkplug метрика/);
    expect(render(false)).not.toContain("Sparkplug");
  });
});
