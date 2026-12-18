import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { X } from "lucide-react";
import type { LogEntry } from "@/components/BottomPanel";
import { Button } from "@/components/ui/button";

const MAX_ROWS = 500;
const POLL_MS = 750;

function source(row: string): string {
  return /^(?:\d+|—) \[([^\]]{1,80})\]/.exec(row)?.[1] ?? "Плата";
}

/** Mounted only by the hidden keyboard shortcut. No closed-window collection. */
export function DiagnosticJournal({
  onClose,
  editorMessages,
}: {
  onClose: () => void;
  editorMessages: LogEntry[];
}) {
  const [rows, setRows] = useState<string[]>([]);
  const [selected, setSelected] = useState("");
  const [status, setStatus] = useState("Подключение к журналу…");

  const seenEditor = useRef(editorMessages.at(-1)?.id ?? 0);
  useEffect(() => {
    const fresh = editorMessages.filter((row) => row.id > seenEditor.current);
    if (!fresh.length) return;
    seenEditor.current = fresh.at(-1)!.id;
    const important = fresh.filter((row) => row.level !== "info");
    if (important.length) {
      setRows((previous) => [
        ...previous,
        ...important.map((row) => `— [Редактор] ${row.text}`),
      ].slice(-MAX_ROWS));
    }
  }, [editorMessages]);

  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    const poll = async () => {
      try {
        const received = await invoke<string[]>("debug_journal", { open: true });
        if (!disposed) {
          if (received.length) setRows((previous) => [...previous, ...received].slice(-MAX_ROWS));
          setStatus("");
        }
      } catch (e) {
        if (!disposed) setStatus(String(e));
      } finally {
        if (!disposed) timer = window.setTimeout(poll, POLL_MS);
      }
    };
    void poll();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      void invoke("debug_journal", { open: false }).catch(() => {});
    };
  }, []);

  const sources = [...new Set(rows.map(source))].sort();
  const lines = selected ? rows.filter((row) => source(row) === selected) : rows;
  return (
    <section
      role="dialog"
      aria-label="Журнал диагностики"
      className="fixed bottom-10 right-4 z-50 flex max-h-[52vh] w-[min(44rem,calc(100vw-2rem))] flex-col gap-2 rounded border bg-card p-3 text-card-foreground shadow-lg"
    >
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-sm font-medium">Журнал диагностики</h2>
        <Button type="button" size="icon" variant="ghost" aria-label="Закрыть журнал" onClick={onClose}>
          <X className="size-4" />
        </Button>
      </div>
      <div className="flex items-center gap-2">
        <label htmlFor="diagnostic-source" className="text-xs">Источник</label>
        <select id="diagnostic-source" value={selected} onChange={(e) => setSelected(e.target.value)} className="h-7 rounded border bg-background px-2 text-xs">
          <option value="">Все источники</option>
          {selected && !sources.includes(selected) && <option value={selected}>{selected}</option>}
          {sources.map((name) => <option key={name} value={name}>{name}</option>)}
        </select>
        <Button type="button" size="sm" variant="ghost" onClick={() => setRows([])} disabled={!rows.length}>
          Очистить
        </Button>
      </div>
      <p className="text-xs text-muted-foreground" role="status">
        {status || (lines.length ? "Для платы время указано в мс от запуска. Свежие записи сверху." : "Ожидание событий. Сбор выключится при закрытии окна.")}
      </p>
      <pre aria-label="Записи журнала" className="selectable min-h-0 overflow-auto whitespace-pre-wrap break-words rounded bg-background p-2 text-xs">
        {lines.slice().reverse().join("\n")}
      </pre>
    </section>
  );
}
