import { useEffect, useMemo, useState, type DragEvent, type FormEvent, type ReactNode } from "react";
import {
  ChevronDown,
  ChevronRight,
  Download,
  FilePlus,
  Folder,
  FolderPlus,
  Library,
  Pencil,
  Trash2,
} from "lucide-react";
import * as api from "@crab/shared/api";
import type { LibItem, LibraryView, UserBlock, UserFolder, UserLibEdit } from "@crab/shared/api";
import { ContextMenu, type MenuItem } from "@/components/ContextMenu";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import { BlockGlyph } from "@/logic/BlockGlyph";
import { glyphFor } from "@crab/shared/logic/glyphs";
import {
  blocksIn,
  currentFolder,
  filterGroups,
  filterUserBlocks,
  itemText,
  leaf,
  subfolders,
} from "@crab/shared/logic/libraryTree";
import { LIBRARY_DRAG_TYPE } from "@crab/shared/logic/ports";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

/** Groups opened during this run; every group starts folded, as in egui. */
let openGroups = new Set<string>();
type LibraryTab = "builtin" | "user";
let shownTab: LibraryTab = "builtin";

type Selected = { kind: "folder"; path: string } | { kind: "block"; type: string } | null;

/** Name asked for a new or renamed folder. */
interface Prompt {
  title: string;
  name: string;
  apply: (name: string) => UserLibEdit;
}

/** The library panel lacks the block editor for now: its buttons say so. */
const LATER = "Будет вместе с редактором блоков";

/** A block row: drag onto the sheet, double click adds it to the current sheet. */
function BlockRow({
  type,
  group,
  text,
  title,
  selected,
  onAdd,
  onSelect,
  onMenu,
}: {
  type: string;
  group: string;
  text: string;
  title: string;
  selected?: boolean;
  onAdd?: (type: string) => void;
  onSelect?: () => void;
  onMenu?: (x: number, y: number) => void;
}) {
  const onDragStart = (e: DragEvent<HTMLDivElement>) => {
    e.dataTransfer.setData(LIBRARY_DRAG_TYPE, type);
    e.dataTransfer.effectAllowed = "copy";
  };
  return (
    <div
      draggable
      onDragStart={onDragStart}
      onClick={onSelect}
      onDoubleClick={() => onAdd?.(type)}
      onContextMenu={(e) => {
        if (!onMenu) return;
        e.preventDefault();
        onSelect?.();
        onMenu(e.clientX, e.clientY);
      }}
      title={title}
      className={cn(
        "flex cursor-grab items-center gap-2 rounded-md px-2 py-0.5 text-xs hover:bg-accent/60 active:cursor-grabbing",
        selected && "bg-accent text-accent-foreground",
      )}
    >
      <BlockGlyph glyph={glyphFor(type, group)} />
      <span className="min-w-0 truncate">{text}</span>
    </div>
  );
}

/** A small icon button of the user toolbar, with its hint. */
function ToolButton({
  icon,
  hint,
  disabled,
  onClick,
}: {
  icon: ReactNode;
  hint: string;
  disabled?: boolean;
  onClick?: () => void;
}) {
  return (
    <Tooltip content={hint}>
      {/* A disabled button gets no pointer events: the span keeps the hint. */}
      <span className="inline-flex">
        <Button
          type="button"
          variant="ghost"
          size="icon"
          aria-label={hint}
          disabled={disabled}
          onClick={onClick}
          className="size-7"
        >
          {icon}
        </Button>
      </span>
    </Tooltip>
  );
}

/** A folding card of a built-in group. */
function GroupCard({
  title,
  count,
  open,
  onToggle,
  children,
}: {
  title: string;
  count: number;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  return (
    <Card className="shadow-none">
      <CardHeader className="p-0">
        <button
          type="button"
          data-debug-panel-nav
          aria-expanded={open}
          onClick={onToggle}
          className="flex w-full items-center gap-1 rounded-md px-2.5 py-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          {open ? (
            <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
          )}
          <CardTitle className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{title}</CardTitle>
          <span className="text-[11px] text-muted-foreground">{count}</span>
        </button>
      </CardHeader>
      {open && <CardContent className="px-1.5 pb-1.5 pt-0">{children}</CardContent>}
    </Card>
  );
}

/** Small window asking the name of a folder. */
function NameDialog({
  prompt,
  onApply,
  onClose,
}: {
  prompt: Prompt;
  onApply: (name: string) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(prompt.name);
  const bad = /[<>:"/\\|?*]/.test(name) || name.trim() === "";
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!bad) onApply(name.trim());
  };
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <Card role="dialog" aria-modal="true" className="w-full max-w-xs">
        <CardHeader>
          <CardTitle className="text-base">{prompt.title}</CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="flex flex-col gap-3">
            <input
              autoFocus
              onFocus={(e) => e.currentTarget.select()}
              aria-label="Название"
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
            />
            {name.trim() !== "" && bad && (
              <span className="text-xs text-destructive">Нельзя использовать символы &lt; &gt; : " / \ | ? *</span>
            )}
            <div className="flex justify-end gap-2">
              <Button type="button" variant="outline" onClick={onClose}>
                Отмена
              </Button>
              <Button type="submit" disabled={bad}>
                ОК
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}

/** A folder of the user tree: a header that folds, subfolders, then blocks. */
function FolderNode({
  folder,
  view,
  selected,
  setSelected,
  onAdd,
  onFolderMenu,
  onBlockMenu,
  top,
}: {
  folder: UserFolder;
  view: LibraryView;
  selected: Selected;
  setSelected: (s: Selected) => void;
  onAdd?: (type: string) => void;
  onFolderMenu: (path: string, x: number, y: number) => void;
  onBlockMenu: (block: UserBlock, x: number, y: number) => void;
  top: boolean;
}) {
  const [open, setOpen] = useState(openGroups.has(`user:${folder.path}`));
  const isSel = selected?.kind === "folder" && selected.path === folder.path;
  const toggle = () => {
    const key = `user:${folder.path}`;
    if (open) openGroups.delete(key);
    else openGroups.add(key);
    setOpen(!open);
  };
  const header = (
    <button
      type="button"
      data-debug-panel-nav
      aria-expanded={open}
      onClick={() => {
        toggle();
        setSelected({ kind: "folder", path: folder.path });
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        setSelected({ kind: "folder", path: folder.path });
        onFolderMenu(folder.path, e.clientX, e.clientY);
      }}
      className={cn(
        "flex w-full items-center gap-1 rounded-md px-2 py-1 text-left text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring",
        isSel ? "font-medium text-primary" : "text-muted-foreground",
      )}
    >
      {open ? <ChevronDown className="size-3.5 shrink-0" /> : <ChevronRight className="size-3.5 shrink-0" />}
      <Folder className="size-3.5 shrink-0" />
      <span className="min-w-0 flex-1 truncate">
        {leaf(folder.path)}
        {folder.version !== undefined && ` · v${folder.version}`}
      </span>
    </button>
  );
  const body = open && (
    <div className={top ? "px-1.5 pb-1.5" : "pl-3"}>
      {subfolders(view.user.folders, folder.path).map((f) => (
        <FolderNode
          key={f.path}
          folder={f}
          view={view}
          selected={selected}
          setSelected={setSelected}
          onAdd={onAdd}
          onFolderMenu={onFolderMenu}
          onBlockMenu={onBlockMenu}
          top={false}
        />
      ))}
      {blocksIn(view.user.blocks, folder.path).map((b) => (
        <BlockRow
          key={b.type}
          type={b.type}
          group={b.group}
          text={b.name}
          title={b.description}
          selected={selected?.kind === "block" && selected.type === b.type}
          onAdd={onAdd}
          onSelect={() => setSelected({ kind: "block", type: b.type })}
          onMenu={(x, y) => onBlockMenu(b, x, y)}
        />
      ))}
    </div>
  );
  // A pack or a section at the top is a card, like a group of the built-in library.
  return top ? (
    <Card className="shadow-none">
      {header}
      {body}
    </Card>
  ) : (
    <div>
      {header}
      {body}
    </div>
  );
}

/**
 * The library of blocks as in the egui editor: «Встроенные» — groups sorted by name, without the
 * blocks that come from the tag tree and the services; «Пользовательские» — packs, folders and
 * blocks of `user_library/` with a toolbar of icon buttons.
 */
export function LibraryPanel({ onAdd }: { onAdd?: (type: string) => void }) {
  const [view, setView] = useState<LibraryView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [opened, setOpened] = useState<Set<string>>(openGroups);
  const [tab, setTab] = useState<LibraryTab>(shownTab);
  const [selected, setSelected] = useState<Selected>(null);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);

  useEffect(() => {
    let cancelled = false;
    api.libraryView().then(
      (v) => {
        if (!cancelled) setView(v);
      },
      (e: unknown) => {
        if (!cancelled) setError(errorText(e));
      },
    );
    return () => {
      cancelled = true;
    };
  }, []);

  const chooseTab = (value: string) => {
    const next: LibraryTab = value === "user" ? "user" : "builtin";
    shownTab = next;
    setTab(next);
  };

  const toggle = (name: string) => {
    setOpened((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      openGroups = next;
      return next;
    });
  };

  const edit = async (change: UserLibEdit) => {
    try {
      setView(await api.userLibraryEdit(change));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  // Web widgets are not blocks of a sheet: they are put on the page in the «Веб» view.
  const groups = useMemo(
    () =>
      filterGroups(
        (view?.builtin ?? []).filter((g) => g.group !== "Веб-интерфейс"),
        query,
      ),
    [view, query],
  );
  const blocks = view?.user.blocks ?? [];
  const folder = currentFolder(selected, blocks);
  const searching = query.trim() !== "";

  const newFolder = (parent: string) =>
    setPrompt({
      title: parent ? `Новая папка в «${leaf(parent)}»` : "Новый раздел",
      name: "",
      apply: (name) => ({ action: "create_folder", parent, name }),
    });
  const renameFolder = (path: string) =>
    setPrompt({
      title: "Переименовать",
      name: leaf(path),
      apply: (name) => ({ action: "rename_folder", path, name }),
    });
  const deleteFolder = (path: string) => {
    if (window.confirm(`Удалить «${leaf(path)}»? Удаляется только пустая папка.`)) {
      void edit({ action: "delete_folder", path });
      setSelected(null);
    }
  };
  const deleteBlock = (block: UserBlock) => {
    if (window.confirm(`Удалить пользовательский блок «${block.name}» (${block.type})? Его папка будет удалена.`)) {
      void edit({ action: "delete_block", kind: block.type });
      setSelected(null);
    }
  };

  const folderMenu = (path: string, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        { label: "Новая папка…", onSelect: () => newFolder(path) },
        { label: "Переименовать…", onSelect: () => renameFolder(path) },
        { label: "Удалить", onSelect: () => deleteFolder(path), danger: true },
      ],
    });
  const blockMenu = (block: UserBlock, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        ...["", ...(view?.user.folders ?? []).map((f) => f.path)]
          .filter((path) => path !== block.group)
          .map((path) => ({
            label: `Перенести в «${path ? path.replace(/\//g, " / ") : "Блоки пользователей"}»`,
            onSelect: () => void edit({ action: "move_block", kind: block.type, folder: path }),
          })),
        { label: "Удалить блок…", onSelect: () => deleteBlock(block), danger: true },
      ],
    });

  const selectedBlock = selected?.kind === "block" ? blocks.find((b) => b.type === selected.type) : undefined;

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <input
        type="search"
        aria-label="Поиск блока"
        placeholder="Поиск блока"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        className="h-7 w-full shrink-0 rounded-md border border-input bg-background px-2 text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
      />

      <Tabs value={tab} onValueChange={chooseTab} className="shrink-0">
        <TabsList className="h-7 w-full p-0.5">
          <TabsTrigger value="builtin" className="h-6 flex-1 text-xs">
            Встроенные
          </TabsTrigger>
          <TabsTrigger value="user" className="h-6 flex-1 text-xs">
            Пользовательские
          </TabsTrigger>
        </TabsList>
      </Tabs>

      {tab === "user" && (
        <div className="flex shrink-0 flex-wrap items-center gap-0.5 border-b border-border pb-1">
          <ToolButton icon={<Library className="size-4" />} hint={`Новый набор блоков. ${LATER}`} disabled />
          <ToolButton
            icon={<FolderPlus className="size-4" />}
            hint={folder ? "Новая папка в выбранном наборе или папке" : "Новый раздел"}
            onClick={() => newFolder(folder)}
          />
          <ToolButton icon={<FilePlus className="size-4" />} hint={`Новый блок. ${LATER}`} disabled />
          <ToolButton icon={<Download className="size-4" />} hint={`Импорт. ${LATER}`} disabled />
          <ToolButton
            icon={<Pencil className="size-4" />}
            hint={
              selected?.kind === "folder"
                ? "Переименовать"
                : selected?.kind === "block"
                  ? `Открыть блок в редакторе. ${LATER}`
                  : "Сначала выберите папку или блок"
            }
            disabled={selected?.kind !== "folder"}
            onClick={() => selected?.kind === "folder" && renameFolder(selected.path)}
          />
          <ToolButton
            icon={<Trash2 className="size-4" />}
            hint={
              selected?.kind === "folder"
                ? "Удалить (только пустую)"
                : selected?.kind === "block"
                  ? "Удалить блок"
                  : "Сначала выберите папку или блок"
            }
            disabled={selected === null}
            onClick={() => {
              if (selected?.kind === "folder") deleteFolder(selected.path);
              else if (selectedBlock) deleteBlock(selectedBlock);
            }}
          />
        </div>
      )}

      {error && (
        <div role="alert" className="text-xs text-destructive">
          {error}
        </div>
      )}

      <ScrollArea className="min-h-0 flex-1">
        <div className="space-y-1.5 pr-1">
          {tab === "builtin" &&
            groups.map((group) => (
              <GroupCard
                key={group.group}
                title={group.group}
                count={group.items.length}
                // A search shows every match, so folded groups open while it is typed.
                open={searching || opened.has(group.group)}
                onToggle={() => toggle(group.group)}
              >
                {group.items.map((item: LibItem) => (
                  <BlockRow
                    key={item.type}
                    type={item.type}
                    group={group.group}
                    text={itemText(item)}
                    title={item.description}
                    onAdd={onAdd}
                  />
                ))}
              </GroupCard>
            ))}

          {tab === "user" && view && !searching && (
            <>
              <div className="px-1 pt-0.5 text-xs font-medium">Блоки пользователей</div>
              {subfolders(view.user.folders, "").map((f) => (
                <FolderNode
                  key={f.path}
                  folder={f}
                  view={view}
                  selected={selected}
                  setSelected={setSelected}
                  onAdd={onAdd}
                  onFolderMenu={folderMenu}
                  onBlockMenu={blockMenu}
                  top
                />
              ))}
              {blocksIn(blocks, "").map((b) => (
                <BlockRow
                  key={b.type}
                  type={b.type}
                  group={b.group}
                  text={b.name}
                  title={b.description}
                  selected={selected?.kind === "block" && selected.type === b.type}
                  onAdd={onAdd}
                  onSelect={() => setSelected({ kind: "block", type: b.type })}
                  onMenu={(x, y) => blockMenu(b, x, y)}
                />
              ))}
              {view.user.folders.length === 0 && blocks.length === 0 && (
                <div className="px-2 py-1.5 text-xs text-muted-foreground">
                  Пусто. Создайте раздел кнопкой с папкой выше.
                </div>
              )}
            </>
          )}

          {tab === "user" &&
            searching &&
            filterUserBlocks(blocks, query).map((b) => (
              <BlockRow
                key={b.type}
                type={b.type}
                group={b.group}
                text={b.group ? `${b.name}  — ${b.group.replace(/\//g, " / ")}` : b.name}
                title={b.description}
                selected={selected?.kind === "block" && selected.type === b.type}
                onAdd={onAdd}
                onSelect={() => setSelected({ kind: "block", type: b.type })}
                onMenu={(x, y) => blockMenu(b, x, y)}
              />
            ))}

          {view &&
            searching &&
            (tab === "builtin" ? groups.length === 0 : filterUserBlocks(blocks, query).length === 0) && (
              <div className="px-2 py-1.5 text-xs text-muted-foreground">Ничего не найдено</div>
            )}
        </div>
      </ScrollArea>

      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      {prompt && (
        <NameDialog
          prompt={prompt}
          onApply={(name) => {
            void edit(prompt.apply(name));
            setPrompt(null);
          }}
          onClose={() => setPrompt(null)}
        />
      )}
    </div>
  );
}
