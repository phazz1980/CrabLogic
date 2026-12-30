import { useEffect, useState, useSyncExternalStore, type ReactNode } from "react";
import { ChevronDown, ChevronRight, ListCollapse, Plus } from "lucide-react";
import * as api from "@crab/shared/api";
import type {
  ArrayItem,
  ElemType,
  ExpanderItem,
  IoPoint,
  LibraryItem,
  ProjectBlockItem,
  PanelSheets,
  StructItem,
  Tree,
  VariableInfo,
} from "@crab/shared/api";
import { ArrayDialog } from "@/components/ArrayDialog";
import { StructDialog } from "@/components/StructDialog";
import { structCaption } from "@crab/shared/logic/arrays";
import { ExpanderDialog, hex } from "@/components/ExpanderDialog";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { LIBRARY_DRAG_TYPE } from "@crab/shared/logic/ports";
import { AutoHidePanel } from "@/components/AutoHidePanel";
import { ContextMenu, type MenuItem } from "@/components/ContextMenu";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Empty, SubGroup, TreeRow, typeClass } from "@/components/treeParts";
import { NetworkTree } from "@/components/NetworkTree";
import { SidebarSectionScope, useFoldedGroup, type SidebarSections } from "./collapseGroups";
import {
  DisplaysFolder,
  I2cFolder,
  ModbusFolder,
  RadioFolder,
  UartFolder,
  type BusActions,
} from "@/components/BusesTree";
import { VariableDialog } from "@/components/VariableDialog";
import type { Mode } from "@/components/NavRail";
import type { PanelSelection } from "@crab/shared/panel/selection";
import { PanelProperties } from "@/panel/PanelProperties";
import { WebPagePanel } from "@/components/WebPagePanel";
import { designerView, onDesignerView, sendToDesigner } from "@crab/shared/components/designerLink";
import {
  INPUT_TAG_TYPES,
  OUTPUT_TAG_TYPES,
  STRUCT_DRAG_TYPE,
  TAG_DRAG_TYPE,
  VAR_DRAG_TYPE,
  variablePortTy,
  type FocusTarget,
} from "@crab/shared/logic/tags";
import { cn } from "@/lib/utils";

const NOT_ON_SHEET = "Не стоит на листе";

/** Colour type of an array element: a byte is drawn as an int. */
function elemPortTy(ty: ElemType): string {
  return ty === "byte" ? "int" : ty;
}

function Row({ name, ty, detail }: { name: string; ty: string; detail?: string }) {
  return (
    <div className="flex items-center justify-between gap-2 rounded-[4px] px-2 py-0.5 text-xs hover:bg-accent/60">
      <span className={cn("min-w-0 truncate", typeClass(ty))} title={name}>
        {name}
      </span>
      {detail && <span className="shrink-0 text-[11px] text-muted-foreground">{detail}</span>}
    </div>
  );
}

/** A group: a folding header with a small «+» right after its title, then its rows. */
function Group({
  title,
  count,
  addTitle,
  onAdd,
  children,
}: {
  title: string;
  count: number;
  addTitle: string;
  onAdd: (x: number, y: number) => void;
  children: ReactNode;
}) {
  const { open, toggle } = useFoldedGroup(true, title);
  return (
    <Card className="shadow-none">
      <CardHeader className="flex-row items-center gap-1 px-2.5 py-1">
        <button
          type="button"
          data-debug-panel-nav
          aria-expanded={open}
          onClick={toggle}
          className="flex min-w-0 items-center gap-1 rounded-[4px] text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          {open ? (
            <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
          )}
          <span className="text-xs font-medium leading-none text-muted-foreground">{title}</span>
        </button>
        <button
          type="button"
          aria-label={addTitle}
          title={addTitle}
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            onAdd(r.left, r.bottom);
          }}
          className="inline-flex size-5 shrink-0 items-center justify-center rounded-[4px] text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <Plus className="size-3.5" />
        </button>
        <span className="ml-auto text-[11px] text-muted-foreground">{count}</span>
      </CardHeader>
      {open && (
        <CardContent className="px-1.5 pb-1.5 pt-0">
          {count === 0 ? <div className="px-2 py-0.5 text-xs text-muted-foreground">Пусто</div> : children}
        </CardContent>
      )}
    </Card>
  );
}

/** The «Блоки проекта» tab: user blocks that came with the project and are not in the library. */
function ProjectBlocks({
  blocks,
  onAdd,
  onSave,
}: {
  blocks: ProjectBlockItem[];
  onAdd: (type: string) => void;
  onSave: (type: string) => void;
}) {
  return (
    <div className="space-y-1.5">
      <p className="px-1 text-[11px] leading-snug text-muted-foreground">
        Блоки, которые пришли с проектом и которых нет в библиотеке программы. Они работают, пока проект открыт, и при
        закрытии проекта уходят из программы (в файле проекта они остаются). Чтобы ставить блок в другие проекты,
        сохраните его в библиотеку.
      </p>
      {blocks.length === 0 ? (
        <Empty text="Таких блоков нет: все пользовательские блоки проекта есть в библиотеке." />
      ) : (
        blocks.map((b) => (
          <div
            key={b.type}
            draggable
            onDragStart={(e) => {
              e.dataTransfer.setData(LIBRARY_DRAG_TYPE, b.type);
              e.dataTransfer.effectAllowed = "copy";
            }}
            onDoubleClick={() => onAdd(b.type)}
            title={[b.description, b.group ? `Раздел в библиотеке: ${b.group.replace(/\//g, " / ")}` : ""]
              .filter(Boolean)
              .join("\n")}
            className="flex cursor-grab items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs hover:bg-accent/60"
          >
            <span className="min-w-0 truncate">{b.name}</span>
            <span className="min-w-0 flex-1 truncate text-[11px] text-muted-foreground">{b.type}</span>
            <button
              type="button"
              title="Сохранить блок в библиотеку программы: он останется и после закрытия проекта"
              className="shrink-0 rounded border border-border px-1.5 text-[11px] hover:bg-accent"
              onClick={() => onSave(b.type)}
            >
              В библиотеку
            </button>
          </div>
        ))
      )}
    </div>
  );
}

function Section({ title, count, children }: { title: string; count: number; children: ReactNode }) {
  return (
    <Card className="shadow-none">
      <CardHeader className="flex-row items-center justify-between px-2.5 py-1">
        <CardTitle className="text-xs text-muted-foreground">{title}</CardTitle>
        <span className="text-[11px] text-muted-foreground">{count}</span>
      </CardHeader>
      <CardContent className="px-1.5 pb-1.5 pt-0">
        {count === 0 ? <div className="px-2 py-0.5 text-xs text-muted-foreground">Пусто</div> : children}
      </CardContent>
    </Card>
  );
}

interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
}

export interface ProjectPanelProps {
  sections: SidebarSections;
  tree: Tree | null;
  mode: Mode;
  error: string | null;
  /** The sheet shown on the canvas: new tags are put there. */
  sheet: number;
  /** Find a tag or a variable on the canvas. */
  onFocus: (target: FocusTarget) => void;
  /** Show the properties of a tag (also one that is not placed). */
  onOpenProperties: (tagId: string) => void;
  /** Reads the project again after a change. */
  onReload: () => Promise<void>;
  /** A short message, such as «Не стоит на листе». */
  onNotice: (text: string) => void;
  onError: (e: unknown) => void;
  /** Selects a device of the panel (and finds it on the sheet, when it is there). */
  /** Changes after every edit (the settings of the web page are read again). */
  revision: number;
  panelSelection: PanelSelection;
  onPanelEdited: (next?: PanelSelection) => void;
  /** The panel document (format, language, errors) for «Свойства схемы». */
  panelInfo: PanelSheets | null;
  /** The view switcher (Логика, Щит…): it hides together with the panel. */
  rail: ReactNode;
  /** Docked (true) or collapsed to a strip that opens as an overlay (false). */
  pinned: boolean;
  onPinnedChange: (pinned: boolean) => void;
}

/** Left panel: in the panel view the palette and the device list, in the logic view the tree. */
export function ProjectPanel({
  sections,
  tree,
  mode,
  error,
  sheet,
  onFocus,
  onOpenProperties,
  onReload,
  onNotice,
  onError,
  revision,
  panelSelection,
  onPanelEdited,
  panelInfo,
  rail,
  pinned,
  onPinnedChange,
}: ProjectPanelProps) {
  const [library, setLibrary] = useState<LibraryItem[]>([]);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<{
    variable: VariableInfo | null;
  } | null>(null);
  const [expanderDialog, setExpanderDialog] = useState<{
    expander: ExpanderItem | null;
  } | null>(null);
  const [tab, setTab] = useState<"tree" | "blocks">("tree");
  const [arrayDialog, setArrayDialog] = useState<{
    array: ArrayItem | null;
  } | null>(null);
  const [structDialog, setStructDialog] = useState<{
    structure: StructItem | null;
  } | null>(null);

  // The widgets of the web page and of the screens, each draggable onto a sheet.
  const [widgets, setWidgets] = useState<{ web: api.WidgetChoice[]; screen: api.WidgetChoice[] }>({
    web: [],
    screen: [],
  });
  useEffect(() => {
    let alive = true;
    Promise.all([api.widgetChoices(false), api.widgetChoices(true)])
      .then(([web, screen]) => alive && setWidgets({ web, screen }))
      .catch(() => alive && setWidgets({ web: [], screen: [] }));
    return () => {
      alive = false;
    };
  }, [tree]);

  useEffect(() => {
    api
      .listBlockTypes()
      .then(setLibrary)
      .catch(() => setLibrary([]));
  }, []);

  const libraryName = (type: string): string => library.find((item) => item.type === type)?.name ?? type;

  // ---- tags ----

  const findTag = (tag: IoPoint) => {
    if (!tag.placed) onNotice(NOT_ON_SHEET);
    else onFocus({ kind: "tag", id: tag.id });
  };

  const propertiesTag = (tag: IoPoint) => {
    if (tag.placed) onFocus({ kind: "tag", id: tag.id });
    onOpenProperties(tag.id);
  };

  const removeTag = async (tag: IoPoint) => {
    if (!window.confirm(`Удалить «${tag.id}» из проекта? Его блоки на листах тоже уйдут.`)) return;
    try {
      await api.runCommand("remove_tag", { id: tag.id });
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  const tagMenu = (tag: IoPoint, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        { label: "Найти на листе", onSelect: () => findTag(tag) },
        { label: "Свойства…", onSelect: () => propertiesTag(tag) },
        {
          label: "Удалить из проекта",
          onSelect: () => void removeTag(tag),
          danger: true,
        },
      ],
    });

  /** Adds a tag of the kind to the tree only; the user drags it onto the sheet. */
  const addTag = async (type: string) => {
    let addedId: string | null = null;
    try {
      const res = (await api.runCommand("add_block", { type, sheet, placed: false })) as { id?: string } | null;
      if (typeof res?.id === "string" && res.id) addedId = res.id;
    } catch (e) {
      onError(e);
    }
    await onReload();
    if (addedId) onOpenProperties(addedId);
  };

  const openTagKinds = (kinds: readonly string[], x: number, y: number) =>
    setMenu({
      x,
      y,
      items: kinds.map((type) => ({
        label: libraryName(type),
        onSelect: () => void addTag(type),
      })),
    });

  // ---- variables ----

  const findVariable = (v: VariableInfo) => {
    if (!v.used) onNotice(NOT_ON_SHEET);
    else onFocus({ kind: "var", name: v.name });
  };

  const removeVariable = async (v: VariableInfo) => {
    if (!window.confirm(`Удалить переменную «${v.name}» из проекта? Её блоки на листах тоже уйдут.`)) {
      return;
    }
    try {
      await api.runCommand("remove_variable", { name: v.name });
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  const variableMenu = (v: VariableInfo, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        { label: "Найти на листе", onSelect: () => findVariable(v) },
        { label: "Свойства…", onSelect: () => setDialog({ variable: v }) },
        {
          label: "Удалить из проекта",
          onSelect: () => void removeVariable(v),
          danger: true,
        },
      ],
    });

  // ---- expanders ----

  const removeExpander = async (e: ExpanderItem) => {
    if (!window.confirm(`Удалить расширитель «${e.id}»?`)) return;
    try {
      await api.runCommand("remove_expander", { id: e.id });
    } catch (err) {
      onError(err);
    }
    await onReload();
  };

  const expanderMenu = (e: ExpanderItem, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        {
          label: "Изменить…",
          onSelect: () => setExpanderDialog({ expander: e }),
        },
        {
          label: "Удалить",
          onSelect: () => void removeExpander(e),
          danger: true,
        },
      ],
    });

  // ---- arrays and structures ----

  /** A change of the arrays and structures; errors go to the App, the tree is read again. */
  const runData = async (edit: api.DataEdit) => {
    try {
      const id = await api.dataEdit(edit);
      if (id) onFocus({ kind: "block", id });
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  const arrayMenu = (a: ArrayItem, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        { label: "Изменить…", onSelect: () => setArrayDialog({ array: a }) },
        {
          label: "Удалить вместе с блоками",
          danger: true,
          onSelect: () => {
            if (window.confirm(`Удалить массив «${a.name}» и блоки, которые с ним работают?`)) {
              void runData({ action: "remove_array", name: a.name });
            }
          },
        },
      ],
    });

  /** A block of the structure on the current sheet, near its top left corner. */
  const addStructBlock = (kind: "struct_pack" | "struct_unpack", name: string) =>
    void runData({
      action: "add_struct_block",
      kind,
      name,
      sheet,
      x: 40,
      y: 40,
    });

  const structMenu = (st: StructItem, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        {
          label: "Изменить…",
          onSelect: () => setStructDialog({ structure: st }),
        },
        {
          label: "Добавить блок: запись",
          onSelect: () => addStructBlock("struct_pack", st.name),
        },
        {
          label: "Добавить блок: чтение",
          onSelect: () => addStructBlock("struct_unpack", st.name),
        },
        {
          label: "Удалить вместе с блоками",
          danger: true,
          onSelect: () => {
            if (window.confirm(`Удалить структуру «${st.name}» и её блоки?`)) {
              void runData({ action: "remove_struct", name: st.name });
            }
          },
        },
      ],
    });

  // ---- project blocks ----

  const addProjectBlock = async (type: string) => {
    try {
      await api.runCommand("add_block", { type, sheet });
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  const saveProjectBlock = async (type: string) => {
    try {
      await api.projectBlockSave(type);
      onNotice(`Блок «${type}» сохранён в библиотеку`);
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  const tagRow = (p: IoPoint) => (
    <TreeRow
      key={p.id}
      name={p.id}
      ty={p.ty}
      detail={p.pin}
      detailWarn={!p.wired}
      missing={!p.placed}
      missingTitle={NOT_ON_SHEET}
      onDragStart={(e) => {
        e.dataTransfer.setData(TAG_DRAG_TYPE, p.id);
        e.dataTransfer.effectAllowed = "copy";
      }}
      onClick={() => findTag(p)}
      onDoubleClick={() => propertiesTag(p)}
      onContextMenu={(x, y) => tagMenu(p, x, y)}
    />
  );

  const variableRow = (v: VariableInfo) => (
    <TreeRow
      key={v.name}
      name={v.name}
      variable
      ty={variablePortTy(v.ty)}
      detail={v.ty}
      missing={!v.used}
      missingTitle="Не используется"
      onDragStart={(e) => {
        e.dataTransfer.setData(VAR_DRAG_TYPE, v.name);
        e.dataTransfer.effectAllowed = "copy";
      }}
      onClick={() => findVariable(v)}
      onDoubleClick={() => setDialog({ variable: v })}
      onContextMenu={(x, y) => variableMenu(v, x, y)}
    />
  );

  // ---- widgets ----

  const findWidget = (w: api.WidgetChoice) => {
    if (!w.placed) onNotice(NOT_ON_SHEET);
    else onFocus({ kind: "block", id: w.id });
  };

  const removeWidget = async (w: api.WidgetChoice) => {
    if (!window.confirm(`Удалить виджет «${w.title}» из проекта? Он уйдёт и со страницы, и с листов.`)) return;
    try {
      await api.runCommand("remove_block", { id: w.id });
    } catch (e) {
      onError(e);
    }
    await onReload();
  };

  /** A folded list of widgets, by page or screen. */
  const widgetRow = (w: api.WidgetChoice) => (
    <TreeRow
      key={w.id}
      name={w.title}
      variable
      ty={w.ty ?? ""}
      detail={w.ty ?? ""}
      title="Щелчок — найти на листе, двойной щелчок — свойства, перетащите на лист"
      missing={!w.placed}
      missingTitle={NOT_ON_SHEET}
      onDragStart={(e) => {
        // Placed on a sheet the same way as a tag.
        e.dataTransfer.setData(TAG_DRAG_TYPE, w.id);
        e.dataTransfer.effectAllowed = "copy";
      }}
      onClick={() => findWidget(w)}
      onDoubleClick={() => onOpenProperties(w.id)}
      onContextMenu={(x, y) =>
        setMenu({
          x,
          y,
          items: [
            { label: "Найти на листе", onSelect: () => findWidget(w) },
            { label: "Свойства…", onSelect: () => onOpenProperties(w.id) },
            { label: "Удалить из проекта", onSelect: () => void removeWidget(w), danger: true },
          ],
        })
      }
    />
  );

  /** Rows by group; «display · screen N» folds the screens under their display. */
  const widgetGroups = (list: api.WidgetChoice[], depth = 0): ReactNode => {
    const part = (w: api.WidgetChoice) => w.group.split(" · ")[depth];
    return [...new Set(list.map(part))].map((title) => {
      const inside = list.filter((w) => part(w) === title);
      return (
        <SubGroup key={title} title={title ?? ""}>
          {inside[0]?.group.split(" · ")[depth + 1] ? (
            <div className="pl-3">{widgetGroups(inside, depth + 1)}</div>
          ) : (
            inside.map(widgetRow)
          )}
        </SubGroup>
      );
    });
  };

  const widgetFolder = (title: string, list: api.WidgetChoice[]) => (
    <SubGroup card title={title} count={list.length} defaultOpen={false}>
      {list.length === 0 ? <Empty text="нет: создайте в конструкторе" /> : widgetGroups(list)}
    </SubGroup>
  );

  const view = useSyncExternalStore(onDesignerView, designerView);
  const busActions: BusActions = {
    onFind: (id) => onFocus({ kind: "block", id }),
    onSettings: onOpenProperties,
    onMenu: (x, y, items) => setMenu({ x, y, items }),
    onReload,
    onNotice,
    onError,
  };

  /** The logic view of egui: «Контроллер: имя (плата)» with the tags and the folders under it. */
  const logicTree = (t: Tree) => (
    <div className="space-y-1.5">
      <SubGroup card title="Теги">
        <SubGroup
          title="Входы"
          count={t.inputs.length}
          addTitle="Добавить вход"
          onAdd={(x, y) => openTagKinds(INPUT_TAG_TYPES, x, y)}
        >
          {t.inputs.length === 0 ? <Empty /> : t.inputs.map(tagRow)}
        </SubGroup>
        <SubGroup
          title="Выходы"
          count={t.outputs.length}
          addTitle="Добавить выход"
          onAdd={(x, y) => openTagKinds(OUTPUT_TAG_TYPES, x, y)}
        >
          {t.outputs.length === 0 ? <Empty /> : t.outputs.map(tagRow)}
        </SubGroup>
        <SubGroup
          title="Переменные"
          count={t.variables.length}
          addTitle="Добавить переменную"
          onAdd={() => setDialog({ variable: null })}
        >
          {t.variables.length === 0 ? <Empty /> : t.variables.map(variableRow)}
        </SubGroup>
        <SubGroup
          title="Расширители"
          count={t.expanders.length}
          addTitle="Добавить расширитель"
          onAdd={() => setExpanderDialog({ expander: null })}
        >
          {t.expanders.length === 0 ? (
            <Empty text="нет" />
          ) : (
            t.expanders.map((e) => (
              <div
                key={e.id}
                role="button"
                tabIndex={0}
                title="Микросхема-расширитель по I²C. Двойной щелчок — изменить; выбрать вывод можно в свойствах входа или выхода."
                onDoubleClick={() => setExpanderDialog({ expander: e })}
                onKeyDown={(ev) => {
                  if (ev.key === "Enter") setExpanderDialog({ expander: e });
                }}
                onContextMenu={(ev) => {
                  ev.preventDefault();
                  expanderMenu(e, ev.clientX, ev.clientY);
                }}
                className="flex cursor-default items-center gap-2 rounded-[4px] px-2 py-0.5 text-xs outline-none hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring"
              >
                <span className="min-w-0 truncate">{e.id}</span>
                <span className="min-w-0 flex-1 truncate text-[11px] text-muted-foreground">
                  {e.chip_name} {hex(e.address)}
                </span>
                <span className="shrink-0 text-[11px] text-muted-foreground">
                  занято {e.taken} из {e.pins}
                </span>
              </div>
            ))
          )}
        </SubGroup>
      </SubGroup>
      <UartFolder uart={t.uart} actions={busActions} />
      <I2cFolder i2c={t.i2c} actions={busActions} />
      <NetworkTree
        modbus={<ModbusFolder groups={t.modbus} actions={busActions} enabled={t.network.modbus_enabled} tcpAvailable={t.network.services.some((s) => (s.kind === "wifi" || s.kind === "ethernet") && s.on)} />}
        modbusUsed={t.modbus.some((g) => g.blocks.length > 0)}
        network={t.network}
        webControls={widgetFolder("Виджеты веб", widgets.web)}
        onFind={(id) => onFocus({ kind: "block", id })}
        onSettings={onOpenProperties}
        onMenu={(x, y, items) => setMenu({ x, y, items })}
        onReload={onReload}
        onNotice={onNotice}
        onError={onError}
      />
      <SubGroup
        card
        title="Массивы"
        count={t.arrays.length}
        addTitle="Добавить массив"
        onAdd={() => setArrayDialog({ array: null })}
      >
        {t.arrays.length === 0 ? (
          <Empty text="нет" />
        ) : (
          t.arrays.map((a) => (
            <TreeRow
              key={a.name}
              name={`${a.name} <${a.type}[${a.len}]>`}
              ty={elemPortTy(a.type)}
              detail=""
              missing={!a.used}
              missingTitle="Не используется"
              title={`${a.description ? `${a.description}\n` : ""}Двойной щелчок — изменить. Блоки работы с массивом (чтение, запись и другие) — в библиотеке справа, группа «Массивы».`}
              onDoubleClick={() => setArrayDialog({ array: a })}
              onContextMenu={(x, y) => arrayMenu(a, x, y)}
            />
          ))
        )}
      </SubGroup>
      <SubGroup
        card
        title="Структуры"
        count={t.structs.length}
        addTitle="Добавить структуру"
        onAdd={() => setStructDialog({ structure: null })}
      >
        {t.structs.length === 0 ? (
          <Empty text="нет" />
        ) : (
          t.structs.map((st) => (
            <TreeRow
              key={st.name}
              name={structCaption(st)}
              ty=""
              detail=""
              missing={!st.placed}
              missingTitle={NOT_ON_SHEET}
              title={`${st.description ? `${st.description}\n` : ""}Перетащите на плату: появится блок «Структура: чтение». Двойной щелчок — изменить. Блоки собрать и разобрать — в библиотеке справа, группа «Массивы».`}
              onDragStart={(e) => {
                e.dataTransfer.setData(STRUCT_DRAG_TYPE, st.name);
                e.dataTransfer.effectAllowed = "copy";
              }}
              onDoubleClick={() => setStructDialog({ structure: st })}
              onContextMenu={(x, y) => structMenu(st, x, y)}
            />
          ))
        )}
      </SubGroup>
      <RadioFolder groups={t.radio} zigbee={t.network.zigbee} actions={busActions} />
      {widgetFolder("Виджеты экрана", widgets.screen)}
    </div>
  );

  const projectBlockCount = tree?.project_blocks.length ?? 0;

  return (
    <AutoHidePanel
      side="left"
      title="Проект"
      width={280}
      pinned={pinned}
      onPinnedChange={onPinnedChange}
      openRequest={0}
      lead={rail}
      headerActions={
        mode !== "panel" && (
          <button
            type="button"
            data-debug-panel-nav
            aria-label="Свернуть всё меню"
            title="Свернуть всё меню"
            onClick={sections.collapseLeft}
            className="inline-flex size-6 shrink-0 items-center justify-center rounded-[4px] text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
          >
            <ListCollapse className="size-3.5" />
          </button>
        )
      }
    >
      {mode === "panel" ? (
        <div className="border-b border-border px-3 py-1.5">
          <div className="text-xs font-medium">Щит</div>
          <div className="truncate text-[11px] text-muted-foreground">
            {tree ? `${tree.name} · ${tree.board_name}` : "Нет данных"}
          </div>
        </div>
      ) : (
        <>
          <div className="border-b border-border px-3 py-1.5">
            <div className="text-xs font-medium">Контроллер</div>
            <div
              className="truncate text-[11px] text-muted-foreground"
              title={tree ? `${tree.name} · ${tree.board}` : undefined}
            >
              {tree ? `${tree.name} · ${tree.board_name}` : "Нет данных"}
            </div>
          </div>
          {mode === "logic" && (
            <Tabs value={tab} onValueChange={(v) => setTab(v as "tree" | "blocks")} className="shrink-0 px-2 pt-2">
              <TabsList className="h-7 w-full p-0.5">
                <TabsTrigger value="tree" className="h-6 flex-1 text-xs">
                  Дерево проекта
                </TabsTrigger>
                <TabsTrigger
                  value="blocks"
                  className="h-6 flex-1 text-xs"
                  title="Пользовательские блоки, которые пришли с проектом и которых нет в библиотеке программы"
                >
                  {projectBlockCount > 0 ? `Блоки проекта (${projectBlockCount})` : "Блоки проекта"}
                </TabsTrigger>
              </TabsList>
            </Tabs>
          )}
        </>
      )}

      <SidebarSectionScope store={sections} side="left" mode={mode}>
        <ScrollArea className="min-h-0 flex-1 space-y-1.5 p-2">
          {error && (
            <div role="alert" className="mb-1.5 text-xs text-destructive">
              {error}
            </div>
          )}

          {mode === "panel" && (
            <>
              <PanelProperties
                info={panelInfo}
                selection={null}
                revision={revision}
                onEdited={onPanelEdited}
                onError={onError}
                schemaOnly
              />
              {panelSelection && (
                <p className="px-1 text-xs text-muted-foreground">
                  Настройки элемента открыты в отдельном окне.
                </p>
              )}
            </>
          )}

          {mode === "web" && <WebPagePanel revision={revision} onEdited={onReload} onError={onError} />}
          {mode === "screens" && tree && (
            <DisplaysFolder
              groups={tree.displays}
              actions={busActions}
              current={view.display}
              onDesigner={(id) => sendToDesigner({ display: id })}
            />
          )}

          {mode === "logic" && tree && tab === "tree" && logicTree(tree)}
          {mode === "logic" && tree && tab === "blocks" && (
            <ProjectBlocks
              blocks={tree.project_blocks}
              onAdd={(type) => void addProjectBlock(type)}
              onSave={(type) => void saveProjectBlock(type)}
            />
          )}

          {mode === "panel" && tree && (
            <>
              <Group
                title="Входы"
                count={tree.inputs.length}
                addTitle="Добавить вход"
                onAdd={(x, y) => openTagKinds(INPUT_TAG_TYPES, x, y)}
              >
                {tree.inputs.map(tagRow)}
              </Group>

              <Group
                title="Выходы"
                count={tree.outputs.length}
                addTitle="Добавить выход"
                onAdd={(x, y) => openTagKinds(OUTPUT_TAG_TYPES, x, y)}
              >
                {tree.outputs.map(tagRow)}
              </Group>

              <Group
                title="Переменные"
                count={tree.variables.length}
                addTitle="Добавить переменную"
                onAdd={() => setDialog({ variable: null })}
              >
                {tree.variables.map((v) => (
                  <TreeRow
                    key={v.name}
                    name={v.name}
                    variable
                    ty={variablePortTy(v.ty)}
                    detail={v.ty}
                    missing={!v.used}
                    missingTitle="Не используется"
                    onDragStart={(e) => {
                      e.dataTransfer.setData(VAR_DRAG_TYPE, v.name);
                      e.dataTransfer.effectAllowed = "copy";
                    }}
                    onClick={() => findVariable(v)}
                    onDoubleClick={() => setDialog({ variable: v })}
                    onContextMenu={(x, y) => variableMenu(v, x, y)}
                  />
                ))}
              </Group>


              <Section title="Листы" count={tree.sheets.length}>
                {tree.sheets.map((s) => (
                  <Row key={s.number} name={`${s.number}. ${s.title}`} ty="" />
                ))}
              </Section>
            </>
          )}
        </ScrollArea>
      </SidebarSectionScope>

      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}

      {arrayDialog && <ArrayDialog array={arrayDialog.array} onClose={() => setArrayDialog(null)} onSaved={onReload} />}
      {structDialog && (
        <StructDialog structure={structDialog.structure} onClose={() => setStructDialog(null)} onSaved={onReload} />
      )}

      {expanderDialog && (
        <ExpanderDialog
          expander={expanderDialog.expander}
          bus={tree?.i2c ?? { set: false, sda: -1, scl: -1, users: [], pins: [] }}
          onClose={() => setExpanderDialog(null)}
          onSaved={onReload}
        />
      )}

      {dialog && <VariableDialog variable={dialog.variable} onClose={() => setDialog(null)} onSaved={onReload} />}
    </AutoHidePanel>
  );
}
