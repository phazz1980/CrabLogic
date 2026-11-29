import { useEffect } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import * as api from "@/api";
import type { PanelSheetInfo, PanelSheets } from "@/api";
import { Button } from "@/components/ui/button";
import { deleteSelection } from "@/panel/actions";
import { SheetView } from "@/panel/SheetView";
import type { PanelSelection } from "@/panel/selection";
import type { PanelData } from "@/panel/usePanel";

export interface PanelViewProps {
  data: PanelData;
  /** Index of the sheet shown (its `index` field). */
  index: number;
  onIndexChange: (index: number) => void;
  /** The selected element of the panel, or null. */
  selection: PanelSelection;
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
}: {
  sheets: PanelSheetInfo[];
  index: number;
  onChange: (index: number) => void;
  onBuild: () => void;
}) {
  const pos = sheets.findIndex((s) => s.index === index);
  const step = (delta: number) => {
    const next = sheets[pos + delta];
    if (next) onChange(next.index);
  };
  return (
    <div className="flex items-center gap-2 border-b border-border bg-card px-2 py-1.5">
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Предыдущий лист"
        onClick={() => step(-1)}
        disabled={pos <= 0}
      >
        <ChevronLeft />
      </Button>
      <select
        aria-label="Лист"
        value={index}
        onChange={(e) => onChange(Number(e.target.value))}
        className="h-8 min-w-0 flex-1 rounded-md border border-input bg-background px-2 text-sm text-foreground"
      >
        {sheets.map((s) => (
          <option key={s.index} value={s.index}>
            {`${s.index + 1}. ${s.title}`}
          </option>
        ))}
      </select>
      <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
        {pos < 0 ? "" : `${pos + 1} / ${sheets.length}`}
      </span>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Следующий лист"
        onClick={() => step(1)}
        disabled={pos < 0 || pos >= sheets.length - 1}
      >
        <ChevronRight />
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
  onSelect,
  onEdited,
  onError,
  onNotice,
}: PanelViewProps) {
  const info: PanelSheets | null = data.info;
  const sheets = info?.sheets ?? [];
  const current = sheets.find((s) => s.index === index);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target?.tagName === "INPUT" || target?.tagName === "TEXTAREA" || target?.tagName === "SELECT") return;
      if (e.key === "Escape") {
        onSelect(null);
        return;
      }
      if (e.key === "Delete") {
        if (!selection) return;
        e.preventDefault();
        deleteSelection(selection).then((done) => {
          if (done) onEdited(null);
        }, onError);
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
  }, [sheets, index, selection, onIndexChange, onSelect, onEdited, onError]);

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
      {sheets.length > 0 && (
        <SheetBar sheets={sheets} index={index} onChange={onIndexChange} onBuild={build} />
      )}
      <div className="flex min-h-0 flex-1 flex-col p-2">
        {data.sheet ? (
          <SheetView
            key={data.sheet.index}
            sheet={data.sheet}
            sheetId={current?.sheet_id ?? null}
            selection={selection}
            onSelect={onSelect}
            onEdited={onEdited}
            onError={onError}
            onOpenSheet={openRef}
          />
        ) : (
          <p className="p-4 text-sm text-muted-foreground">
            {data.error ?? "Загрузка листа…"}
          </p>
        )}
      </div>
    </main>
  );
}
