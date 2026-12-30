import type { DragEvent, ReactNode } from "react";
import * as api from "@crab/shared/api";
import type { NetworkTree as NetworkData, ServiceItem, SparkplugItem, SparkplugKind, TopicItem } from "@crab/shared/api";
import type { MenuItem } from "@/components/ContextMenu";
import { Switch } from "@/components/Switch";
import { Empty, SubGroup, TreeRow } from "@/components/treeParts";
import { cn } from "@/lib/utils";
import { TAG_DRAG_TYPE } from "@crab/shared/logic/tags";

const CHILD_MENU_CLASS = "my-1.5 pl-3";

const NOT_ON_SHEET = "Не стоит на листе";

export interface NetworkTreeProps {
  network: NetworkData;
  /** Finds a block on its sheet. */
  onFind: (id: string) => void;
  /** Opens the settings of a block (the properties window). */
  onSettings: (id: string) => void;
  onMenu: (x: number, y: number, items: MenuItem[]) => void;
  onReload: () => Promise<void>;
  onNotice: (text: string) => void;
  onError: (e: unknown) => void;
  /** The «Modbus» folder, at the end of «Сеть» as in egui. */
  modbus?: ReactNode;
  /** Some Modbus block exists: the folder opens. */
  modbusUsed?: boolean;
  /** Controls shown directly beneath the web-interface switch, only while enabled. */
  webControls?: ReactNode;
}

/**
 * The «Сеть» folder as in egui (`netpanel.rs`): a service is a flat row with a switch; MQTT has
 * its publications and subscriptions under it. Rows of hidden blocks are dragged onto a sheet
 * whole (`place_on_sheet`, as tags). The web interface is not here: it lives in the «Веб» view.
 */
export function NetworkTree({
  network,
  onFind,
  onSettings,
  onMenu,
  onReload,
  onNotice,
  onError,
  modbus,
  modbusUsed,
  webControls,
}: NetworkTreeProps) {
  const run = async (work: () => Promise<unknown>) => {
    try {
      await work();
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  const toggle = (kind: string, on: boolean) => void run(() => api.serviceEdit({ action: "toggle", kind, on }));
  const remove = (id: string) => void run(() => api.runCommand("remove_block", { id }));
  const find = (id: string, placed: boolean) => (placed ? onFind(id) : onNotice(NOT_ON_SHEET));
  const dragBlock = (id: string) => (e: DragEvent<HTMLDivElement>) => {
    e.dataTransfer.setData(TAG_DRAG_TYPE, id);
    e.dataTransfer.effectAllowed = "copy";
  };

  const serviceMenu = (s: ServiceItem, x: number, y: number) => {
    const items: MenuItem[] = [];
    if (s.id) items.push({ label: "Настройки…", onSelect: () => onSettings(s.id!) });
    items.push({ label: s.on ? "Выключить" : "Включить", onSelect: () => toggle(s.kind, !s.on) });
    if (s.id) {
      items.push({
        label: "Блок целиком удалить",
        danger: true,
        onSelect: () => s.kind === "mqtt" ? remove(s.id!) : toggle(s.kind, false),
      });
    }
    onMenu(x, y, items);
  };

  const itemMenu = (id: string, placed: boolean, x: number, y: number) => {
    const items: MenuItem[] = [];
    if (placed) items.push({ label: "Найти на плате", onSelect: () => onFind(id) });
    items.push({ label: "Свойства…", onSelect: () => onSettings(id) });
    items.push({ label: "Удалить из проекта", danger: true, onSelect: () => remove(id) });
    onMenu(x, y, items);
  };

  const blockRow = (t: Pick<TopicItem, "id" | "placed">, name: string) => (
    <TreeRow
      key={t.id}
      name={name}
      ty=""
      detail=""
      missing={!t.placed}
      missingTitle={NOT_ON_SHEET}
      title={
        t.placed
          ? "Щелчок — найти на плате. Двойной щелчок — свойства; перетащите на плату, чтобы переставить."
          : "Перетащите на плату. Двойной щелчок — свойства."
      }
      onDragStart={dragBlock(t.id)}
      onClick={() => find(t.id, t.placed)}
      onDoubleClick={() => onSettings(t.id)}
      onContextMenu={(x, y) => itemMenu(t.id, t.placed, x, y)}
    />
  );

  const topicGroup = (kind: TopicItem["kind"], title: string, add: string) => {
    const list = network.topics.filter((t) => t.kind === kind);
    return (
      <SubGroup
        title={title}
        count={list.length}
        addTitle={add}
        onAdd={() => void run(() => api.serviceEdit({ action: "add_topic", kind }))}
      >
        {list.length === 0 ? <Empty text="нет" /> : list.map((t) => blockRow(t, `${t.topic || "без топика"} (${t.id})`))}
      </SubGroup>
    );
  };

  const sparkplugName = (kind: SparkplugKind) =>
    kind === "sparkplug_node" ? "Sparkplug B узел" : kind === "sparkplug_command" ? "Sparkplug команда" : "Sparkplug метрика";
  const sparkplugGroup = (list: SparkplugItem[]) => (
    <SubGroup
      title="Sparkplug B"
      count={list.length}
      addTitle="Добавить блок Sparkplug B"
      expandOnAdd
      onAdd={(x, y) => {
        const kinds: SparkplugKind[] = list.some((b) => b.kind === "sparkplug_node")
          ? ["sparkplug_metric", "sparkplug_command"]
          : ["sparkplug_node", "sparkplug_metric", "sparkplug_command"];
        onMenu(x, y, kinds.map((kind) => ({
          label: sparkplugName(kind),
          onSelect: () => void run(() => api.serviceEdit({ action: "add_sparkplug", kind })),
        })));
      }}
    >
      {list.length === 0 ? <Empty text="нет" /> : list.map((b) =>
        blockRow(b, b.caption ? `${sparkplugName(b.kind)}: ${b.caption} (${b.id})` : sparkplugName(b.kind))
      )}
    </SubGroup>
  );

  const serviceRow = (s: ServiceItem) => {
    const id = s.id;
    const draggable = id !== null && s.pullable;
    return (
      <div key={s.kind}>
        <div
          role="button"
          tabIndex={0}
          draggable={draggable}
          onDragStart={draggable ? dragBlock(id) : undefined}
          title={
            id === null
              ? "Включите переключателем"
              : draggable
                ? s.placed
                  ? "Двойной щелчок — настройки; перетащите, чтобы переставить блок на плате"
                  : "Двойной щелчок — настройки; перетащите весь блок на плату"
                : "Двойной щелчок — настройки"
          }
          onClick={() => id && s.placed && onFind(id)}
          onDoubleClick={() => id && onSettings(id)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && id) onSettings(id);
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            serviceMenu(s, e.clientX, e.clientY);
          }}
          className="flex cursor-default items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs outline-none hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span className={cn("min-w-0 flex-1 truncate font-medium", !s.on && "text-muted-foreground")}>{s.title}</span>
          <Switch
            checked={s.on}
            label={s.on ? `Выключить: ${s.title}` : `Включить: ${s.title}`}
            onChange={(on) => toggle(s.kind, on)}
          />
        </div>
        {s.kind === "web_ui" && s.on && webControls && <div className={CHILD_MENU_CLASS}>{webControls}</div>}
        {s.on && id !== null && s.kind === "mqtt" && (
          <div className={CHILD_MENU_CLASS}>
            {topicGroup("mqtt_publish", "Публикации", "+ публикация")}
            {topicGroup("mqtt_subscribe", "Подписки", "+ подписка")}
            {network.sparkplug && sparkplugGroup(network.sparkplug)}
          </div>
        )}
      </div>
    );
  };

  return (
    <SubGroup card title="Сеть" defaultOpen={modbusUsed || network.services.some((s) => s.on)}>
      {network.services.map(serviceRow)}
      {modbus}
    </SubGroup>
  );
}
