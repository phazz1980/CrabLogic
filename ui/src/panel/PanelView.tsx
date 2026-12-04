import { useCallback, useEffect, useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import * as api from "@crab/shared/api";
import type { PanelSheetInfo, PanelSheets } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { deleteSelection } from "@crab/shared/panel/actions";
import { toUnits } from "@crab/shared/panel/geometry";
import { PanelDialog } from "@/panel/PanelDialog";
import { SheetView } from "@/panel/SheetView";
import { deleteTargets, nudgeKeys, type PanelGroup, type PanelSelection } from "@crab/shared/panel/selection";
import { copyTargets } from "@crab/shared/panel/clipboard";
import type { PanelData } from "@/panel/usePanel";

export interface PanelViewProps {
  data: PanelData;
  /** Index of the sheet shown (its `index` field). */
  index: number;
  onIndexChange: (index: number) => void;
  /** The selected element of the panel, or null. */
  selection: PanelSelection;
  /** The group of the last frame, or null. */
  group: PanelGroup | null;
  onGroup: (group: PanelGroup | null) => void;
  /** Bumped after every change; the settings window reads the device again. */
  revision: number;
  onSelect: (sel: PanelSelection) => void;
  /** After an edit: the selection to show next; undefined keeps the current one. */
  onEdited: (next?: PanelSelection) => void;
  onError: (e: unknown) => void;
  /** A short message for the status bar, such as the path of a PDF. */
  onNotice: (text: string) => void;
}

function SheetBar({
  sheets,
  index,
  onChange,
  onBuild,
  onSheetEdit,
}: {
  sheets: PanelSheetInfo[];
  index: number;
  onChange: (index: number) => void;
  onBuild: () => void;
  onSheetEdit: (edit: { kind: "add_free" } | { kind: "delete_free"; index: number }) => void;
}) {
  const pos = sheets.findIndex((s) => s.index === index);
  return (
    <div className="flex h-8 shrink-0 items-end border-b border-border bg-card pl-1">
      <div role="tablist" aria-label="Листы щита" className="flex min-w-0 items-end gap-0.5 overflow-x-auto [scrollbar-width:none]">
        {sheets.map((s) => (
          <button
            key={s.index}
            type="button"
            role="tab"
            aria-selected={s.index === index}
            onClick={() => onChange(s.index)}
            className={`flex h-7 max-w-48 shrink-0 items-center rounded-t-md border border-b-0 px-3 text-xs ${
              s.index === index
                ? "border-border bg-background font-semibold text-foreground"
                : "border-transparent text-muted-foreground hover:bg-accent/60"
            }`}
          >
            <span className="truncate">{`${s.index + 1}. ${s.title}`}</span>
          </button>
        ))}
      </div>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Добавить свободный лист"
        title="Добавить свободный лист"
        onClick={() => onSheetEdit({ kind: "add_free" })}
      >
        <Plus />
      </Button>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Удалить свободный лист"
        title="Удалить текущий свободный лист"
        disabled={sheets[pos]?.kind !== "free"}
        onClick={() => onSheetEdit({ kind: "delete_free", index: Number(sheets[pos]?.sheet_id?.split(":")[1]) })}
      >
        <Trash2 />
      </Button>
      <Button variant="ghost" size="sm" aria-label="Собрать PDF" onClick={onBuild}>
        PDF
      </Button>
    </div>
  );
}

/** The panel centre: sheet bar, then the sheet. PgUp and PgDn switch sheets, Esc clears the selection, Delete removes it. */
export function PanelView({
  data,
  index,
  onIndexChange,
  selection,
  group,
  onGroup,
  revision,
  onSelect,
  onEdited,
  onError,
  onNotice,
}: PanelViewProps) {
  const info: PanelSheets | null = data.info;
  const sheets = info?.sheets ?? [];
  const current = sheets.find((s) => s.index === index);
  /** The window with the settings of an element: open while it is not null. */
  const [settings, setSettings] = useState<PanelSelection>(null);
  /** Device ids copied by Ctrl+C or «Копировать»; kept across sheets. */
  const [clipboard, setClipboard] = useState<string[]>([]);

  /** Pastes the clipboard on this sheet, shifted by 20 mm; the copies come out as a group, or one device. */
  const paste = useCallback(() => {
    if (clipboard.length === 0) return;
    api.panelPaste(clipboard, index, 20, 20).then((ids) => {
      if (ids.length === 1) onEdited({ kind: "device", id: ids[0] });
      else if (ids.length > 1) {
        onGroup({ devices: ids, wires: [] });
        onEdited();
      }
    }, onError);
  }, [clipboard, index, onEdited, onError, onGroup]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target?.tagName === "INPUT" || target?.tagName === "TEXTAREA" || target?.tagName === "SELECT") return;
      if (e.key === "Escape") {
        onSelect(null);
        return;
      }
      // By the key code, so that Ctrl+C and Ctrl+V also work on a Russian layout (Ctrl+С, Ctrl+М).
      if ((e.ctrlKey || e.metaKey) && e.code === "KeyC") {
        const ids = copyTargets(selection, group);
        // Text selected in a message wins over copying elements.
        if (ids.length === 0 || window.getSelection()?.toString()) return;
        e.preventDefault();
        setClipboard(ids);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.code === "KeyV") {
        if (clipboard.length === 0) return;
        e.preventDefault();
        paste();
        return;
      }
      if (e.key === "Delete") {
        const targets = deleteTargets(selection, group);
        if (targets.length === 0) return;
        e.preventDefault();
        // Sequential: each device asks its own confirmation.
        (async () => {
          let done = false;
          for (const t of targets) if (await deleteSelection(t)) done = true;
          if (done) onEdited(null);
        })().catch(onError);
        return;
      }
      if (e.key.startsWith("Arrow")) {
        // 1 mm per press, 5 mm with Shift; layout edits take page units.
        e.preventDefault();
        const keys = nudgeKeys(data.sheet?.items ?? [], selection, group);
        if (keys.length === 0) return;
        const step = toUnits(e.shiftKey ? 5 : 1);
        const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
        const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
        if (dx === 0 && dy === 0) return;
        api.panelLayoutEdit({ kind: "move_many", keys, dx, dy }).then(() => onEdited(), onError);
        return;
      }
      if (e.key !== "PageUp" && e.key !== "PageDown") return;
      e.preventDefault();
      const pos = sheets.findIndex((s) => s.index === index);
      const next = sheets[pos + (e.key === "PageDown" ? 1 : -1)];
      if (next) onIndexChange(next.index);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [sheets, index, selection, group, data.sheet, clipboard, paste, onIndexChange, onSelect, onEdited, onError]);

  const build = () => {
    if (!info) return;
    api
      .runCommand("build_panel", { format: info.format.toLowerCase(), lang: info.lang })
      .then((res) => {
        const file = (res as { file?: unknown } | null)?.file;
        onNotice(typeof file === "string" ? `PDF записан: ${file}` : "PDF записан");
      })
      .catch(onError);
  };

  /** A reference of a sheet (its id, its sheet id or its index) opens that sheet. */
  // The backend sends the index of the sheet (a number, from 0); ids are accepted too.
  const openRef = (ref: string | number) => {
    const text = String(ref);
    const found = sheets.find((s) => s.sheet_id === text || s.id === text || String(s.index) === text);
    if (found) onIndexChange(found.index);
    else onNotice(`Нет листа «${ref}»`);
  };

  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col">
      <SheetBar
        sheets={sheets}
        index={index}
        onChange={onIndexChange}
        onBuild={build}
        onSheetEdit={(edit) =>
          api
            .panelSheetEdit(edit)
            .then(() => {
              // Removing the shown sheet leaves the index past the end: step back to the last one.
              if (edit.kind === "delete_free") {
                const rest = sheets.filter((s) => s.sheet_id !== `free:${edit.index}`);
                const last = rest[rest.length - 1];
                if (last && last.index < index) onIndexChange(last.index);
              }
              onEdited();
            })
            .catch(onError)
        }
      />
      {sheets.length === 0 && (
        <p className="px-3 py-2 text-xs text-muted-foreground">
          Листов пока нет. Нажмите «+» или перетащите элемент из палитры — лист появится сам.
        </p>
      )}
      <div className="flex min-h-0 flex-1 flex-col p-2">
        {data.sheet ? (
          <SheetView
            key={data.sheet.index}
            sheet={data.sheet}
            sheetId={current?.sheet_id ?? null}
            selection={selection}
            onSelect={onSelect}
            group={group}
            onGroup={onGroup}
            onEdited={onEdited}
            onError={onError}
            canPaste={clipboard.length > 0}
            onCopy={setClipboard}
            onPaste={paste}
            onOpenSheet={openRef}
            onOpenSettings={(sel) => setSettings(sel)}
          />
        ) : (
          <p className="p-4 text-sm text-muted-foreground">
            {data.error ?? "Загрузка листа…"}
          </p>
        )}
      </div>
      {settings && (
        <PanelDialog
          info={info}
          selection={settings}
          revision={revision}
          onEdited={(next) => {
            onEdited(next);
            if (next !== undefined) setSettings(next);
          }}
          onError={onError}
          onClose={() => setSettings(null)}
          sheetItems={data.sheet?.items}
        />
      )}
    </main>
  );
}
