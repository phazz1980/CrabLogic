import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ModbusFolder, RadioFolder, UartFolder } from "./BusesTree";
import { NetworkTree } from "./NetworkTree";
import { createSidebarSections, SidebarSectionScope } from "./collapseGroups";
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
    const rendered = renderToStaticMarkup(<SidebarSectionScope store={createSidebarSections()} side="left" mode="logic">{group}</SidebarSectionScope>);
    expect(rendered).toContain('aria-expanded="false"');
    expect(rendered).not.toContain("Network contents");
  });

  it("keeps defaults, separates modes and clears only the left sidebar", () => {
    const sections = createSidebarSections();
    const changed = vi.fn();
    const unsubscribe = sections.subscribe(changed);

    sections.toggle("left/logic/tags/", false);
    sections.toggle("left/logic/tags/outputs/", false);
    sections.toggle("left/screens/displays/", false);
    sections.toggle("right/web/widgets/", true);
    const group = <SubGroup title="widgets"><span>Contents</span></SubGroup>;
    const render = (store = sections) => renderToStaticMarkup(
      <SidebarSectionScope store={store} side="right" mode="web">{group}</SidebarSectionScope>,
    );
    expect(render()).toContain('aria-expanded="false"');
    expect(render(createSidebarSections())).toContain('aria-expanded="true"');
    expect(sections.read("right/screens/widgets/")).toBeUndefined();

    sections.collapseLeft();
    expect(sections.read("left/logic/tags/")).toBeUndefined();
    expect(sections.read("left/logic/tags/outputs/")).toBeUndefined();
    expect(sections.read("left/screens/displays/")).toBeUndefined();
    expect(sections.read("right/web/widgets/")).toBe(false);
    expect(changed).toHaveBeenCalledTimes(5);
    unsubscribe();
    sections.toggle("right/web/widgets/", true);
    expect(sections.read("right/web/widgets/")).toBeUndefined();
    expect(changed).toHaveBeenCalledTimes(5);
  });

  it("shows the managed Zigbee connection only under Radio on C6", () => {
    const actions = {
      onFind() {}, onSettings() {}, onMenu() {}, onReload: async () => {}, onNotice() {}, onError() {},
    };
    const zigbee = { enabled: true, join: [{ id: "join", caption: "join", ty: "", placed: false }], on_off: [] };
    const store = createSidebarSections();
    store.toggle("left/logic/" + encodeURIComponent("Радио") + "/", false);
    store.toggle("left/logic/" + encodeURIComponent("Сеть") + "/", false);
    const scoped = (child: React.ReactNode) => renderToStaticMarkup(
      <SidebarSectionScope store={store} side="left" mode="logic">{child}</SidebarSectionScope>,
    );
    expect(scoped(<RadioFolder groups={[]} actions={actions} />)).not.toContain("Zigbee");
    const render = (enabled: boolean) => scoped(<RadioFolder groups={[]} zigbee={{ ...zigbee, enabled }} actions={actions} />);
    expect(render(false)).toContain('aria-checked="false"');
    expect(render(false)).not.toContain("Подключение к сети");
    expect(render(true)).toContain("Радио");
    expect(render(true)).toContain("Подключение к сети");
    expect(render(true)).not.toContain("Добавить подключение к сети Zigbee");
    const network = scoped(<NetworkTree network={{ services: [], topics: [], pages: [], zigbee }} {...actions} />);
    expect(network).toContain("Сеть");
    expect(network).not.toContain("Zigbee");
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