import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronUp } from "lucide-react";
import * as api from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export interface LogEntry {
  id: number;
  level: "info" | "ok" | "warning" | "error";
  text: string;
  block?: string;
}

export interface BottomPanelProps {
  log: LogEntry[];
  onClearLog: () => void;
  onFocusBlock?: (id: string) => void;
  selectedPort: string | null;
  busy: boolean;
  /** The debug link is on: it owns the port, the monitor shows its console. */
  debugOn: boolean;
}

const BAUDS = [9600, 19200, 38400, 57600, 74880, 115200, 230400, 460800, 921600] as const;
const KEEP = 5000;

type Ending = "none" | "lf" | "crlf";
const ENDINGS: { id: Ending; label: string; text: string }[] = [
  { id: "none", label: "без окончания", text: "" },
  { id: "lf", label: "\\n", text: "\n" },
  { id: "crlf", label: "\\r\\n", text: "\r\n" },
];

type LineKind = "board" | "sent" | "note";

interface MonitorLine {
  id: number;
  time: string;
  text: string;
  kind: LineKind;
}

function formatTime(d = new Date()): string {
  const pad = (n: number, len = 2) => String(n).padStart(len, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

function logColor(level: LogEntry["level"]): string {
  switch (level) {
    case "ok":
      return "text-emerald-600 dark:text-emerald-400";
    case "warning":
      return "text-(--md-warning)";
    case "error":
      return "text-destructive";
    default:
      return "text-card-foreground";
  }
}

/** Bottom collapsible panel matching egui: «Сообщения» + «Монитор порта». */
export function BottomPanel({ log, onClearLog, onFocusBlock, selectedPort, busy, debugOn }: BottomPanelProps) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"log" | "monitor">("log");
  const [height, setHeight] = useState(180);

  // Monitor state
  const [want, setWant] = useState(false);
  const [connected, setConnected] = useState(false);
  const [statusText, setStatusText] = useState("Отключено");
  const [baud, setBaud] = useState<number>(115200);
  const [timestamps, setTimestamps] = useState(true);
  const [autoscroll, setAutoscroll] = useState(true);
  const [paused, setPaused] = useState(false);
  const [filter, setFilter] = useState("");
  const [ending, setEnding] = useState<Ending>("crlf");
  const [input, setInput] = useState("");
  const [lines, setLines] = useState<MonitorLine[]>([]);
  const [held, setHeld] = useState<MonitorLine[]>([]);
  const [unread, setUnread] = useState(0);

  const lineId = useRef(1);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;
  const monitorVisibleRef = useRef(open && tab === "monitor");
  monitorVisibleRef.current = open && tab === "monitor";
  const wantRef = useRef(want);
  wantRef.current = want;

  const logScrollRef = useRef<HTMLDivElement>(null);
  const monScrollRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const pushLines = useCallback((items: { kind: LineKind; text: string }[]) => {
    if (items.length === 0) return;
    const now = formatTime();
    const created: MonitorLine[] = items.map((item) => ({
      id: lineId.current++,
      time: now,
      text: item.text,
      kind: item.kind,
    }));

    if (!monitorVisibleRef.current) {
      setUnread((u) => u + created.length);
    }

    if (pausedRef.current) {
      const boardItems = created.filter((c) => c.kind === "board");
      const otherItems = created.filter((c) => c.kind !== "board");
      if (boardItems.length > 0) {
        setHeld((prev) => [...prev, ...boardItems].slice(-KEEP));
      }
      if (otherItems.length > 0) {
        setLines((prev) => [...prev, ...otherItems].slice(-KEEP));
      }
    } else {
      setLines((prev) => [...prev, ...created].slice(-KEEP));
    }
  }, []);

  useEffect(() => {
    const unsub = api.onMonitor((ev) => {
      setConnected(ev.connected);
      setStatusText(ev.status);
      const batch: { kind: LineKind; text: string }[] = [];
      if (ev.note) batch.push({ kind: "note", text: ev.note });
      for (const l of ev.lines) batch.push({ kind: "board", text: l });
      pushLines(batch);
    });
    return () => {
      unsub();
      if (wantRef.current) {
        void api.monitorStop();
      }
    };
  }, [pushLines]);

  useEffect(() => {
    if (open && tab === "monitor") setUnread(0);
  }, [open, tab]);

  useEffect(() => {
    if (open && tab === "log" && logScrollRef.current) {
      logScrollRef.current.scrollTop = logScrollRef.current.scrollHeight;
    }
  }, [log, open, tab]);

  useEffect(() => {
    if (open && tab === "monitor" && autoscroll && monScrollRef.current) {
      monScrollRef.current.scrollTop = monScrollRef.current.scrollHeight;
    }
  }, [lines, open, tab, autoscroll]);

  const startMonitor = useCallback(
    async (nextBaud: number) => {
      try {
        const initial = await api.monitorStart(selectedPort, nextBaud);
        setWant(true);
        setConnected(initial.connected);
        setStatusText(initial.status);
        if (initial.note || initial.lines.length > 0) {
          const batch: { kind: LineKind; text: string }[] = [];
          if (initial.note) batch.push({ kind: "note", text: initial.note });
          for (const l of initial.lines) batch.push({ kind: "board", text: l });
          pushLines(batch);
        }
      } catch (e) {
        setWant(false);
        setConnected(false);
        const msg = e instanceof Error ? e.message : String(e);
        setStatusText(msg);
        pushLines([{ kind: "note", text: msg }]);
      }
    },
    [pushLines, selectedPort],
  );

  // The debug link takes the port or lets it go: an open monitor attaches to the console of the
  // session, or opens the port again.
  const debugSeen = useRef(debugOn);
  useEffect(() => {
    if (debugSeen.current === debugOn) return;
    debugSeen.current = debugOn;
    if (wantRef.current) void startMonitor(baud);
  }, [debugOn, baud, startMonitor]);

  const toggleConnect = useCallback(() => {
    if (want) {
      setWant(false);
      setConnected(false);
      setStatusText("Отключено");
      void api.monitorStop();
    } else {
      void startMonitor(baud);
    }
  }, [baud, startMonitor, want]);

  const changeBaud = useCallback(
    (nextBaud: number) => {
      setBaud(nextBaud);
      if (want) {
        void startMonitor(nextBaud);
      }
    },
    [startMonitor, want],
  );

  const togglePause = useCallback(() => {
    if (paused) {
      setPaused(false);
      if (held.length > 0) {
        setLines((prev) => [...prev, ...held].slice(-KEEP));
        setHeld([]);
      }
    } else {
      setPaused(true);
    }
  }, [held, paused]);

  const visibleLines = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return lines;
    return lines.filter((l) => l.text.toLowerCase().includes(q));
  }, [filter, lines]);

  const formatLine = useCallback(
    (l: MonitorLine) => {
      const mark = l.kind === "sent" ? "→ " : l.kind === "note" ? "— " : "";
      return timestamps ? `${l.time}  ${mark}${l.text}` : `${mark}${l.text}`;
    },
    [timestamps],
  );

  const copyVisible = useCallback(() => {
    const text = visibleLines.map(formatLine).join("\n");
    void navigator.clipboard?.writeText(text);
  }, [formatLine, visibleLines]);

  const clearMonitor = useCallback(() => {
    setLines([]);
    setHeld([]);
  }, []);

  const sendInput = useCallback(async () => {
    if (!connected) return;
    const text = input;
    const suffix = ENDINGS.find((e) => e.id === ending)?.text ?? "";
    setInput("");
    try {
      await api.monitorSend(`${text}${suffix}`);
      pushLines([{ kind: "sent", text }]);
      inputRef.current?.focus();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      pushLines([{ kind: "note", text: msg }]);
    }
  }, [connected, ending, input, pushLines]);

  const startResize = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      const startY = e.clientY;
      const startH = height;
      const onMove = (ev: MouseEvent) => {
        const next = Math.max(100, Math.min(480, startH + (startY - ev.clientY)));
        setHeight(next);
      };
      const onUp = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
      };
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    },
    [height],
  );

  const pickTab = (next: "log" | "monitor") => {
    if (tab !== next || !open) {
      setTab(next);
      setOpen(true);
    }
  };

  const lastLog = log.length > 0 ? log[log.length - 1] : null;
  const lastLogLine = lastLog ? lastLog.text.split(/\r?\n/)[0] : "";

  return (
    <section className="flex shrink-0 flex-col border-t border-border bg-card text-card-foreground">
      {open && (
        <div
          onMouseDown={startResize}
          title="Потяните, чтобы изменить высоту панели"
          className="h-1 w-full cursor-ns-resize bg-transparent transition-colors hover:bg-primary/40"
        />
      )}

      {/* Header bar */}
      <div className="flex h-7 shrink-0 items-center gap-1.5 px-2 text-xs">
        <button
          type="button"
          data-debug-panel-nav
          onClick={() => setOpen((v) => !v)}
          title={open ? "Свернуть панель" : "Развернуть панель"}
          className="flex size-5 items-center justify-center rounded-[4px] border border-border bg-background/70 text-muted-foreground hover:bg-accent hover:text-accent-foreground"
        >
          {open ? <ChevronDown className="size-3.5" /> : <ChevronUp className="size-3.5" />}
        </button>

        <button
          type="button"
          data-debug-panel-nav
          onClick={() => pickTab("log")}
          className={cn(
            "rounded-[4px] px-2 py-0.5 text-xs transition-colors",
            tab === "log"
              ? "bg-primary/15 font-medium text-primary ring-1 ring-primary/40"
              : "text-muted-foreground hover:bg-accent hover:text-accent-foreground",
          )}
        >
          Сообщения
        </button>

        <button
          type="button"
          data-debug-panel-nav
          onClick={() => pickTab("monitor")}
          className={cn(
            "rounded-[4px] px-2 py-0.5 text-xs transition-colors",
            tab === "monitor"
              ? "bg-primary/15 font-medium text-primary ring-1 ring-primary/40"
              : "text-muted-foreground hover:bg-accent hover:text-accent-foreground",
          )}
        >
          {unread > 0 ? `Монитор порта (${unread})` : "Монитор порта"}
        </button>

        {tab === "log" && (
          <>
            <span className="mx-1 h-4 w-px bg-border" />
            {open ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={onClearLog}
                className="h-5 px-2 text-[11px]"
              >
                Очистить
              </Button>
            ) : (
              lastLog && (
                <span className={cn("min-w-0 flex-1 truncate font-mono text-xs", logColor(lastLog.level))}>
                  {lastLogLine}
                </span>
              )
            )}
          </>
        )}
      </div>

      {/* Body */}
      {open && (
        <div style={{ height }} className="flex min-h-0 flex-col border-t border-border bg-background/40">
          {tab === "log" ? (
            <div ref={logScrollRef} className="selectable min-h-0 flex-1 overflow-y-auto px-3 py-1.5 font-mono text-xs">
              {log.length === 0 ? (
                <div className="text-muted-foreground">Сообщений нет</div>
              ) : (
                log.map((entry) => (
                  entry.block && onFocusBlock ? (
                    <button key={entry.id} type="button" title="Найти блок на схеме" onClick={() => onFocusBlock(entry.block!)} className={cn("block w-full text-left whitespace-pre-wrap break-words leading-5 hover:underline", logColor(entry.level))}>{entry.text}</button>
                  ) : <div key={entry.id} className={cn("whitespace-pre-wrap break-words leading-5", logColor(entry.level))}>
                    {entry.text}
                  </div>
                ))
              )}
            </div>
          ) : (
            <div className="flex min-h-0 flex-1 flex-col">
              {/* Monitor toolbar */}
              <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-2.5 py-1 text-xs">
                <span
                  className={cn(
                    "text-sm leading-none",
                    connected ? "text-emerald-600 dark:text-emerald-400" : "text-muted-foreground",
                  )}
                  title={connected ? "Подключено" : "Отключено"}
                >
                  ●
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={busy && !want}
                  onClick={toggleConnect}
                  className="h-6 px-2 text-xs"
                >
                  {want ? "Отключить" : "Подключить"}
                </Button>
                <select
                  aria-label="Скорость порта"
                  value={baud}
                  onChange={(e) => changeBaud(Number(e.target.value))}
                  className="h-6 rounded border border-input bg-background px-1.5 text-xs text-foreground outline-none"
                >
                  {BAUDS.map((b) => (
                    <option key={b} value={b}>
                      {b} бод
                    </option>
                  ))}
                </select>
                <span className="max-w-52 truncate text-muted-foreground" title={statusText}>
                  {busy && want ? "Порт занят заливкой" : statusText}
                </span>

                <span className="h-4 w-px bg-border" />

                <label className="flex cursor-pointer items-center gap-1 text-xs text-foreground">
                  <input
                    type="checkbox"
                    checked={timestamps}
                    onChange={(e) => setTimestamps(e.target.checked)}
                    className="accent-primary"
                  />
                  Время
                </label>
                <label className="flex cursor-pointer items-center gap-1 text-xs text-foreground">
                  <input
                    type="checkbox"
                    checked={autoscroll}
                    onChange={(e) => setAutoscroll(e.target.checked)}
                    className="accent-primary"
                  />
                  Автопрокрутка
                </label>
                <button
                  type="button"
                  onClick={togglePause}
                  className={cn(
                    "rounded-[4px] px-2 py-0.5 text-xs transition-colors",
                    paused
                      ? "bg-primary/15 font-medium text-primary ring-1 ring-primary/40"
                      : "text-muted-foreground hover:bg-accent hover:text-accent-foreground",
                  )}
                >
                  {paused ? `Продолжить (+${held.length})` : "Пауза"}
                </button>
                <input
                  type="text"
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                  placeholder="фильтр"
                  className="h-6 w-28 rounded border border-input bg-background px-2 text-xs text-foreground outline-none focus:border-primary"
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={copyVisible}
                  className="h-6 px-2 text-xs"
                >
                  Копировать
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={clearMonitor}
                  className="h-6 px-2 text-xs"
                >
                  Очистить
                </Button>
              </div>

              {/* Monitor lines */}
              <div
                ref={monScrollRef}
                className="selectable min-h-0 flex-1 overflow-auto px-3 py-1.5 font-mono text-xs"
              >
                {visibleLines.map((l) => (
                  <div
                    key={l.id}
                    className={cn(
                      "whitespace-pre leading-5",
                      l.kind === "sent" && "text-primary",
                      l.kind === "note" && "text-muted-foreground",
                      l.kind === "board" && "text-card-foreground",
                    )}
                  >
                    {formatLine(l)}
                  </div>
                ))}
              </div>

              {/* Monitor input row */}
              <div className="flex shrink-0 items-center gap-1.5 border-t border-border px-2.5 py-1">
                <input
                  ref={inputRef}
                  type="text"
                  disabled={!connected}
                  value={input}
                  onChange={(e) => setInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void sendInput();
                    }
                  }}
                  placeholder={connected ? "строка для платы, Enter — отправить" : "монитор не подключён"}
                  className="h-6 min-w-0 flex-1 rounded border border-input bg-background px-2 text-xs text-foreground outline-none focus:border-primary disabled:opacity-50"
                />
                <select
                  aria-label="Окончание строки"
                  value={ending}
                  onChange={(e) => setEnding(e.target.value as Ending)}
                  className="h-6 rounded border border-input bg-background px-1.5 text-xs text-foreground outline-none"
                >
                  {ENDINGS.map((e) => (
                    <option key={e.id} value={e.id}>
                      {e.label}
                    </option>
                  ))}
                </select>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={!connected}
                  onClick={() => void sendInput()}
                  className="h-6 px-2.5 text-xs"
                >
                  Отправить
                </Button>
              </div>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
