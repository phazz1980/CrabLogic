import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ModbusFolder, UartFolder, ZigbeeFolder } from "./BusesTree";
import { CollapseGroupsContext } from "./collapseGroups";
import { SubGroup } from "./treeParts";

describe("project groups", () => {
  it("UART starts closed without the add-settings button", () => {
    const actions = {
      onFind() {}, onSettings() {}, onMenu() {}, onReload: async () => {}, onNotice() {}, onError() {},
    };
    const uart = { ports: [], reads: [], sends: [], can_add_read: true };
    const html = renderToStaticMarkup(<UartFolder uart={uart} actions={actions} />);
    expect(html).toContain("UART");
    expect(html).not.toContain("блок настройки UART");
  });

  it("offers dragging only from a supported enabled UART row", () => {
    const actions = {
      onFind() {}, onSettings() {}, onMenu() {}, onReload: async () => {}, onNotice() {}, onError() {},
    };
    const ports = [0, 1, 2].map((number) => ({
      number, block: null, users: [], missing: false, pullable: number === 2,
      config: number === 2 ? { number, speed: 9600, format: "8N1", rx: 16, tx: 17, de: -1, rx_buffer: 256 } : null,
    }));
    const html = renderToStaticMarkup(<UartFolder uart={{ ports, reads: [], sends: [], can_add_read: true }} actions={actions} />);
    expect(html.match(/draggable="true"/g)).toHaveLength(1);
    expect(html).not.toContain("UART0 нельзя перетащить");
    expect(html).toMatch(/draggable="true"[^>]*>[^<]*<span[^>]*>UART2/);
  });

  it("starts groups closed in the project panel even if they usually open by default", () => {
    const group = <SubGroup title="Network" defaultOpen><span>Network contents</span></SubGroup>;
    expect(renderToStaticMarkup(group)).toContain("Network contents");
    const rendered = renderToStaticMarkup(<CollapseGroupsContext.Provider value={0}>{group}</CollapseGroupsContext.Provider>);
    expect(rendered).toContain('aria-expanded="false"');
    expect(rendered).not.toContain("Network contents");
  });

  it("shows the managed Zigbee connection directly below the switch on C6", () => {
    const actions = {
      onFind() {}, onSettings() {}, onMenu() {}, onReload: async () => {}, onNotice() {}, onError() {},
    };
    expect(renderToStaticMarkup(<ZigbeeFolder actions={actions} />)).toBe("");
    const render = (enabled: boolean) => renderToStaticMarkup(<ZigbeeFolder
      zigbee={{ enabled, join: [{ id: "join", caption: "join", ty: "", placed: false }], on_off: [] }} actions={actions} />);
    expect(render(false)).toContain('aria-checked="false"');
    expect(render(false)).not.toContain("Блоки Zigbee");
    expect(render(true)).not.toContain("Блоки Zigbee");
    expect(render(true)).toContain('aria-expanded="false"');
    expect(render(true)).toContain("Подключение к сети");
    expect(render(true)).not.toContain("Добавить подключение к сети Zigbee");
  });

  it("shows role groups only while Modbus is enabled and needs a network for TCP", () => {
    const actions = {
      onFind() {}, onSettings() {}, onMenu() {}, onReload: async () => {}, onNotice() {}, onError() {},
    };
    const groups = [
      { kind: "modbus_rtu_master", caption: "RTU Master", hint: "", can_add: true, blocks: [] },
      { kind: "modbus_rtu_slave", caption: "RTU Slave", hint: "", can_add: true, blocks: [] },
      { kind: "modbus_tcp_master", caption: "TCP Master", hint: "", can_add: true, blocks: [] },
      { kind: "modbus_tcp_slave", caption: "TCP Slave", hint: "", can_add: true, blocks: [] },
    ];
    const render = (enabled: boolean, tcpAvailable: boolean) =>
      renderToStaticMarkup(<ModbusFolder groups={groups} actions={actions} enabled={enabled} tcpAvailable={tcpAvailable} />);
    expect(render(false, true)).not.toContain("Master");
    expect(render(true, false)).toContain("RTU Master");
    expect(render(true, false)).not.toContain("TCP Master");
    expect(render(true, true)).toContain("TCP Master");
    expect(render(true, true)).toContain("TCP Slave");
    expect(render(true, true)).toContain('role="switch" aria-checked="true"');
  });
});