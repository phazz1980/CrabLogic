import { useState, type ReactNode } from "react";
import * as api from "@crab/shared/api";
import type { BlockRow, BusEdit, DisplayGroup, I2cTree, RoleGroup, TagItem, UartItem, UartTree, ZigbeeTree } from "@crab/shared/api";
import type { MenuItem } from "@/components/ContextMenu";
import { Switch } from "@/components/Switch";
import { Empty, SubGroup, TreeRow } from "@/components/treeParts";
import { SettingsIcon } from "@/components/SettingsIcon";
import { ZigbeeDeviceDialog } from "@/components/ZigbeeDeviceDialog";
import { UartDialog } from "@/components/UartDialog";
import { UartReadDialog } from "@/components/UartReadDialog";
import { I2cDialog } from "@/components/I2cDialog";
import { cn } from "@/lib/utils";
import { TAG_DRAG_TYPE, UART_DRAG_TYPE } from "@crab/shared/logic/tags";

const NOT_ON_SHEET = "Не стоит на листе";

/** What every folder here needs from the panel. */
export interface BusActions {
  /** Finds a block on its sheet. */
  onFind: (id: string) => void;
  /** Opens the properties window of a block. */
  onSettings: (id: string) => void;
  onMenu: (x: number, y: number, items: MenuItem[]) => void;
  onReload: () => Promise<void>;
  onNotice: (text: string) => void;
  onError: (e: unknown) => void;
}

/** Runs a change of these folders; errors go to the App, the tree is read again. */
function useBus({ onReload, onError }: BusActions) {
  return (edit: BusEdit) =>
    void (async () => {
      try {
        await api.busEdit(edit);
      } catch (e) {
        onError(e);
      }
      await onReload();
    })();
}

/**
 * A block waiting in the tree or standing on a sheet, as `radiopanel::row` in egui: dragged onto a
 * sheet whole, a click finds it, a double click opens its properties, the menu deletes it.
 */
function BlockLine({ row, actions, extra, managed = false }: {
  row: BlockRow; actions: BusActions; extra?: ReactNode; managed?: boolean;
}) {
  const bus = useBus(actions);
  return (
    <>
      <TreeRow
        name={row.caption}
        ty={row.ty}
        detail=""
        missing={!row.placed && !managed}
        missingTitle={NOT_ON_SHEET}
        title={
          row.placed
            ? "Щелчок — найти на плате. Двойной щелчок — свойства; перетащите на плату, чтобы переставить."
            : "Перетащите на плату. Двойной щелчок — свойства."
        }
        onDragStart={(e) => {
          e.dataTransfer.setData(TAG_DRAG_TYPE, row.id);
          e.dataTransfer.effectAllowed = "copy";
        }}
        onClick={() => (row.placed ? actions.onFind(row.id) : !managed && actions.onNotice(NOT_ON_SHEET))}
        onDoubleClick={() => actions.onSettings(row.id)}
        onContextMenu={(x, y) => {
          const items: MenuItem[] = [];
          if (row.placed) items.push({ label: "Найти на плате", onSelect: () => actions.onFind(row.id) });
          items.push({ label: "Свойства…", onSelect: () => actions.onSettings(row.id) });
          if (!managed) items.push({
            label: "Удалить из проекта",
            danger: true,
            onSelect: () => bus({ action: "remove", id: row.id }),
          });
          actions.onMenu(x, y, items);
        }}
      />
      {extra}
    </>
  );
}

function TagLines({ tags, actions }: { tags: TagItem[]; actions: BusActions }) {
  return (
    <>
      {tags.map((t) => (
        <BlockLine
          key={t.id}
          row={t}
          actions={actions}
          extra={t.conflicts.map((c) => (
            <div key={c} className="px-2 text-[11px] text-destructive">
              {c}
            </div>
          ))}
        />
      ))}
    </>
  );
}

/** A role group of Modbus or radio: «+ RTU Master» and its blocks (with devices and tags). */
function Roles({ groups, actions }: { groups: RoleGroup[]; actions: BusActions }) {
  const bus = useBus(actions);
  return (
    <>
      {groups.map((g) => (
        <SubGroup
          key={g.kind}
          sectionId={g.kind}
          title={g.caption.replace(/^\+ /, "")}
          count={g.blocks.length}
          addTitle={g.can_add ? `${g.caption}${g.hint ? ` — ${g.hint}` : ""}` : undefined}
          onAdd={g.can_add ? () => bus({ action: "add", kind: g.kind }) : undefined}
        >
          {g.blocks.length === 0 ? (
            <Empty text="нет" />
          ) : (
            g.blocks.map((b) => (
              <div key={b.row.id}>
                <BlockLine row={b.row} actions={actions} />
                <div className="pl-3">
                  {b.devices !== null ? (
                    <SubGroup
                      sectionId={"slaves:" + b.row.id}
                      title="Slave"
                      count={b.devices.length}
                      addTitle={
                        b.full
                          ? undefined
                          : "Добавить slave (устройство Modbus) под этот master. Предел числа slave задаётся параметром «Макс. slave» в настройках master"
                      }
                      onAdd={b.full ? undefined : () => bus({ action: "add_device", master: b.row.id })}
                    >
                      {b.devices.map((d) => (
                        <div key={d.id}>
                          <TreeRow
                            name={d.caption}
                            ty=""
                            detail=""
                            missing={false}
                            missingTitle=""
                            title="Двойной щелчок — свойства (Unit ID, адрес, порт)"
                            onDoubleClick={() => actions.onSettings(d.id)}
                            onContextMenu={(x, y) =>
                              actions.onMenu(x, y, [
                                { label: "Свойства…", onSelect: () => actions.onSettings(d.id) },
                                {
                                  label: "Удалить из проекта (вместе с тегами)",
                                  danger: true,
                                  onSelect: () => bus({ action: "remove", id: d.id }),
                                },
                              ])
                            }
                          />
                          <div className="pl-3">
                            <TagGroup owner={d.id} tags={d.tags} actions={actions} />
                          </div>
                        </div>
                      ))}
                    </SubGroup>
                  ) : (
                    g.kind.startsWith("modbus_") && <TagGroup owner={b.row.id} tags={b.tags} actions={actions} />
                  )}
                </div>
              </div>
            ))
          )}
        </SubGroup>
      ))}
    </>
  );
}

function TagGroup({ owner, tags, actions }: { owner: string; tags: TagItem[]; actions: BusActions }) {
  const bus = useBus(actions);
  return (
    <SubGroup
      title="Теги"
      sectionId={"tags:" + owner}
      count={tags.length}
      addTitle="Добавить тег: регистр или бит. Адрес — следующий свободный в таблице Holding"
      onAdd={() => bus({ action: "add_tag", owner })}
    >
      {tags.length === 0 ? <Empty text="нет" /> : <TagLines tags={tags} actions={actions} />}
    </SubGroup>
  );
}

/** «Сеть → Modbus». */
export function ModbusFolder({ groups, actions, enabled, tcpAvailable = false }: { groups: RoleGroup[]; actions: BusActions; enabled?: boolean; tcpAvailable?: boolean }) {
  const toggle = async (on: boolean) => {
    try {
      await api.serviceEdit({ action: "toggle", kind: "modbus", on });
      await actions.onReload();
      actions.onNotice("Настройка Modbus применится после загрузки проекта и перезапуска контроллера.");
    } catch (error) {
      actions.onError(error);
    }
  };
  const visible = groups.filter((group) => tcpAvailable || !group.kind.startsWith("modbus_tcp_"));
  return (
    <div>
      <div className="flex items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs hover:bg-accent/60">
        <span className={cn("min-w-0 flex-1 truncate font-medium", !enabled && "text-muted-foreground")}>Modbus</span>
        <Switch
          checked={enabled ?? false}
          disabled={enabled === undefined}
          label={enabled === undefined ? "Modbus: нужен обновлённый редактор" : enabled ? "Выключить: Modbus" : "Включить: Modbus"}
          onChange={(on) => void toggle(on)}
        />
      </div>
      {enabled && <div className="my-1.5 pl-3"><Roles groups={visible} actions={actions} /></div>}
    </div>
  );
}

/** «Радио → Zigbee» (ESP32-C6). */
function ZigbeeFolder({ zigbee, actions }: { zigbee?: ZigbeeTree; actions: BusActions }) {
  const bus = useBus(actions);
  const [dialogOpen, setDialogOpen] = useState(false);
  if (!zigbee) return null;
  const sensors = zigbee.sensors ?? [];
  const devices = zigbee.devices ?? [];
  const toggle = async (on: boolean) => {
    try {
      await api.serviceEdit({ action: "toggle", kind: "zigbee", on });
      await actions.onReload();
      actions.onNotice("Настройки Zigbee применятся после загрузки проекта и перезапуска контроллера.");
    } catch (error) {
      actions.onError(error);
    }
  };
  return (
    <div>
      {dialogOpen && (
        <ZigbeeDeviceDialog
          onClose={() => setDialogOpen(false)}
          onSaved={actions.onReload}
        />
      )}
      <div className="flex items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs hover:bg-accent/60">
        <span className={cn("min-w-0 flex-1 truncate font-medium", !zigbee.enabled && "text-muted-foreground")}>Zigbee</span>
        <Switch checked={zigbee.enabled} label={zigbee.enabled ? "Выключить Zigbee" : "Включить Zigbee"} onChange={(on) => void toggle(on)} />
      </div>
      {zigbee.enabled && <div className="my-1.5 pl-3">
        {zigbee.join.map((row) => <BlockLine key={row.id} row={{ ...row, caption: "Подключение к сети" }} actions={actions} managed />)}
        {zigbee.join.length > 0 && <SubGroup
          title="Виртуальные устройства"
          count={devices.length}
          defaultOpen
          addTitle={devices.length < 4 ? "Создать виртуальное устройство Zigbee" : undefined}
          onAdd={() => setDialogOpen(true)}
        >
          {devices.length === 0 && <Empty text="Пусто" />}
          {devices.map((dev) => (
            <SubGroup
              key={dev.id}
              title={`${dev.name} · S${dev.slot} (${dev.kind_label})`}
              count={dev.endpoints.length}
              defaultOpen
              addTitle={dev.endpoints.length < 16 ? `Добавить Endpoint в «${dev.name}»` : undefined}
              expandOnAdd
              onAdd={() => bus({ action: "zigbee_endpoint_add", device_id: dev.id })}
            >
              {dev.endpoints.length === 0 && <Empty text="Нажми «+», чтобы добавить Endpoint" />}
              {dev.endpoints.map((ep) => <BlockLine key={ep.id} row={ep} actions={actions} />)}
              <button
                type="button"
                className="mt-0.5 rounded px-2 py-0.5 text-[11px] text-destructive hover:bg-accent/60"
                onClick={() => bus({ action: "zigbee_device_remove", id: dev.id })}
              >Удалить устройство</button>
            </SubGroup>
          ))}
        </SubGroup>}
        {zigbee.on_off.length > 0 && <SubGroup title="Вкл/выкл" count={zigbee.on_off.length}
          defaultOpen addTitle={zigbee.join.length > 0 ? "Добавить Zigbee Вкл/выкл" : undefined}
          expandOnAdd onAdd={() => bus({ action: "add", kind: "zigbee_on_off" })}>
          {zigbee.on_off.map((row) => <BlockLine key={row.id} row={row} actions={actions} />)}
        </SubGroup>}
        {zigbee.sensors && sensors.length > 0 && <SubGroup title="Датчики (эксперимент)" count={sensors.length}
          defaultOpen addTitle={zigbee.join.length > 0 && sensors.length < 4 ? "Добавить датчик Zigbee" : undefined}
          expandOnAdd onAdd={() => bus({ action: "add", kind: "zigbee_sensor_probe" })}>
          {sensors.map((row) => <BlockLine key={row.id} row={row} actions={actions} />)}
        </SubGroup>}
      </div>}
    </div>
  );
}

/** Wireless protocols share one card but keep their own settings. */
export function RadioFolder({ groups, zigbee, actions }: { groups: RoleGroup[]; zigbee?: ZigbeeTree; actions: BusActions }) {
  const used = groups.some((g) => g.blocks.length > 0);
  return (
    <SubGroup card title="Радио" defaultOpen={used || Boolean(zigbee?.enabled)}>
      <ZigbeeFolder zigbee={zigbee} actions={actions} />
      <SubGroup title="LoRa E220" defaultOpen={used}>
        <Roles groups={groups} actions={actions} />
      </SubGroup>
    </SubGroup>
  );
}

/** «UART»: the UARTs of the chip with a switch, then the blocks of exchange. */
export function UartFolder({ uart, actions }: { uart: UartTree; actions: BusActions }) {
  const bus = useBus(actions);
  const [dialog, setDialog] = useState<UartItem | null>(null);
  const [addRead, setAddRead] = useState(false);
  const used = uart.ports.some((p) => p.config || p.users.length > 0);

  const portRow = (p: UartItem) => {
    let caption = `UART${p.number}`;
    if (p.config) caption += ` · ${p.config.speed} ${p.config.format}`;
    if (p.users.length > 0) caption += ` · использует: ${p.users.join(", ")}`;
    if (p.missing) caption += " · нет на этой плате";
    const canConfigure = p.config !== null && !p.missing;
    return (
      <div key={p.number}>
        <div
          title={p.pullable ? "Потяни на схему; двойной щелчок — настройки UART" : canConfigure ? "Двойной щелчок: настройки UART" : undefined}
          draggable={p.pullable || undefined}
          onDragStart={p.pullable ? (e) => {
            e.dataTransfer.setData(UART_DRAG_TYPE, String(p.number));
            e.dataTransfer.effectAllowed = "copy";
          } : undefined}
          onClick={p.control ? () => actions.onFind(p.control!) : undefined}
          onDoubleClick={canConfigure ? () => setDialog(p) : undefined}
          className="flex cursor-default items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs outline-none hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span className={cn("min-w-0 flex-1 truncate", p.missing && "text-destructive")}>{caption}</span>
          <Switch
              checked={p.config !== null}
              disabled={Boolean(p.block)}
              label={p.config ? `Выключить UART${p.number}` : `Включить UART${p.number}`}
              onChange={(on) => bus({ action: "uart_toggle", number: p.number, on })}
          />
        </div>
      </div>
    );
  };

  return (
    <SubGroup
      card
      title="UART"
      defaultOpen={used}
    >
      <p className="px-2 text-[11px] leading-snug text-muted-foreground">
        USB — заливка, отладка и монитор порта, без настроек. UART0 — консоль мастера. Для смены настроек UART загрузите проект и перезапустите контроллер.
      </p>
      {uart.ports.map(portRow)}
      <SubGroup
        title="Чтение"
        count={uart.reads.length}
        expandOnAdd
        addTitle={uart.read_ports !== undefined || uart.can_add_read ? "Добавить чтение UART" : undefined}
        onAdd={() => uart.read_ports !== undefined ? setAddRead(true) : bus({ action: "add", kind: "uart_read" })}
      >
        {uart.reads.length === 0 ? (
          <Empty text="нет" />
        ) : (
          uart.reads.map((r) => <BlockLine key={r.id} row={r} actions={actions} />)
        )}
      </SubGroup>
      <SubGroup
        title="Отправка"
        count={uart.sends.length}
        addTitle="Добавить блок отправки UART"
        onAdd={() => bus({ action: "add", kind: "uart_send" })}
      >
        {uart.sends.length === 0 ? (
          <Empty text="нет" />
        ) : (
          uart.sends.map((r) => <BlockLine key={r.id} row={r} actions={actions} />)
        )}
      </SubGroup>
      {addRead && uart.read_ports && (
        <UartReadDialog ports={uart.read_ports} onClose={() => setAddRead(false)} onSaved={actions.onReload} />
      )}
      {dialog?.config && (
        <UartDialog config={dialog.config} legacy={Boolean(dialog.block)} onClose={() => setDialog(null)} onSaved={actions.onReload} />
      )}
    </SubGroup>
  );
}

/** «Дисплеи»: OLED and LCD with their menu block and the screen designer. */
export function DisplaysFolder({
  groups,
  actions,
  onDesigner,
  current,
}: {
  groups: DisplayGroup[];
  actions: BusActions;
  /** Opens the display in the screen constructor (a click on the row). */
  onDesigner: (display: string) => void;
  /** The display the constructor shows. */
  current?: string | null;
}) {
  const bus = useBus(actions);
  return (
    <SubGroup card title="Дисплеи" defaultOpen>
      {groups.map((g) => (
        <SubGroup
          key={g.kind}
          sectionId={g.kind}
          title={g.caption.replace(/^\+ /, "")}
          count={g.displays.length}
          addTitle={`Добавить дисплей ${g.caption.replace(/^\+ /, "")}`}
          onAdd={() => bus({ action: "add", kind: g.kind })}
        >
          {g.displays.length === 0 ? (
            <Empty text="нет" />
          ) : (
            g.displays.map((d) => (
              <TreeRow
                key={d.row.id}
                name={d.row.caption}
                ty=""
                detail={`${d.menu ? "меню" : ""}${d.row.id === current ? " ●" : ""}`}
                missing={false}
                missingTitle={NOT_ON_SHEET}
                title="Щелчок — открыть в конструкторе экранов. Двойной щелчок — свойства; перетащите на плату (вид «Логика»), чтобы поставить."
                onDragStart={(e) => {
                  e.dataTransfer.setData(TAG_DRAG_TYPE, d.row.id);
                  e.dataTransfer.effectAllowed = "copy";
                }}
                action={
                  <button
                    type="button"
                    title="Настройки дисплея"
                    aria-label="Настройки дисплея"
                    onClick={(e) => {
                      e.stopPropagation();
                      actions.onSettings(d.row.id);
                    }}
                    onKeyDown={(e) => e.stopPropagation()}
                    className="inline-flex size-5 shrink-0 items-center justify-center rounded-[4px] text-muted-foreground hover:bg-accent hover:text-foreground"
                  >
                    <SettingsIcon className="size-3.5" />
                  </button>
                }
                onClick={() => onDesigner(d.row.id)}
                onDoubleClick={() => actions.onSettings(d.row.id)}
                onContextMenu={(x, y) => {
                  const items: MenuItem[] = [];
                  if (d.row.placed) items.push({ label: "Найти на плате", onSelect: () => actions.onFind(d.row.id) });
                  items.push({ label: "Свойства…", onSelect: () => actions.onSettings(d.row.id) });
                  items.push({
                    label: d.menu ? "Убрать блок меню" : "Добавить блок меню",
                    onSelect: () => bus({ action: "display_menu", display: d.row.id, on: !d.menu }),
                  });
                  items.push({
                    label: "Удалить дисплей",
                    danger: true,
                    onSelect: () => bus({ action: "remove", id: d.row.id }),
                  });
                  actions.onMenu(x, y, items);
                }}
              />
            ))
          )}
        </SubGroup>
      ))}
    </SubGroup>
  );
}

/** «Шина I²C»: the shared bus of the project; a double click or «Настройки…» sets its pins. */
export function I2cFolder({ i2c, actions }: { i2c: I2cTree; actions: BusActions }) {
  const [dialog, setDialog] = useState(false);
  const caption = i2c.set
    ? `SDA GPIO${i2c.sda} · SCL GPIO${i2c.scl}`
    : i2c.sda >= 0
      ? `по умолчанию платы: SDA GPIO${i2c.sda} · SCL GPIO${i2c.scl}`
      : "не задана";
  return (
    <SubGroup card title="Шина I²C" defaultOpen>
      <div
        role="button"
        tabIndex={0}
        title="Двойной щелчок — выводы шины. Все блоки и расширители на шине используют эти выводы."
        onDoubleClick={() => setDialog(true)}
        onKeyDown={(e) => {
          if (e.key === "Enter") setDialog(true);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          actions.onMenu(e.clientX, e.clientY, [{ label: "Выводы шины…", onSelect: () => setDialog(true) }]);
        }}
        className="flex cursor-default items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs outline-none hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className="min-w-0 flex-1 truncate">{caption}</span>
        <span className="shrink-0 text-[11px] text-muted-foreground">{i2c.users.length}</span>
      </div>
      {i2c.users.length > 0 && (
        <div className="px-2 pb-0.5 text-[11px] text-muted-foreground">на шине: {i2c.users.join(", ")}</div>
      )}
      {dialog && <I2cDialog bus={i2c} onClose={() => setDialog(false)} onSaved={actions.onReload} />}
    </SubGroup>
  );
}
