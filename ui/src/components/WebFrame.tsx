import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { isServer, isTauri } from "@crab/shared/api";
import { onSimFrame, simFrame } from "@/logic/simStore";
import { currentPageBase } from "@crab/shared/webbase";
import {
  designerView,
  onPanelDrag,
  panelDragText,
  sendToDesigner,
  setDesignerTarget,
  setFromDesigner,
  wantedWidget,
  wantWidget,
  type PaletteItem,
} from "@crab/shared/components/designerLink";

type Reach = "checking" | "ok" | "down";

/** How long to wait for crablogic-web before the hint is shown (browser only). */
const PROBE_MS = 2000;

export interface WebFrameProps {
  /** Path of the page under the base address, such as `/screens`. */
  path: string;
  /** A constructor (web, screens): its settings and palette live in the editor's panels. */
  designer?: boolean;
  /** Changes after every edit: the constructor reloads the project. */
  revision?: number;
  /** A value the page sets by hand: the editor routes it to the board (debug) or the simulation. */
  onSet: (port: string, value: boolean | number | string) => void;
}

/**
 * Full-size frame of a built-in web page. Inside Tauri the page always loads from its scheme.
 * In a browser the page is served by `crablogic-web`; if it does not answer, a hint is shown.
 */
export function WebFrame({ path, designer = false, revision = 0, onSet }: WebFrameProps) {
  // Read once: the widget a double click on the sheet asked for.
  const [show] = useState(wantedWidget);
  useEffect(() => wantWidget(null), []);
  const url =
    currentPageBase() + path + (designer ? "?embed=1" + (show ? `&show=${encodeURIComponent(show)}` : "") : "");
  const browser = !isTauri() && !isServer();
  const [reach, setReach] = useState<Reach>(browser ? "checking" : "ok");
  const [attempt, setAttempt] = useState(0);
  const frame = useRef<HTMLIFrameElement>(null);
  const dragText = useSyncExternalStore(onPanelDrag, panelDragText);

  // The simulation of the editor goes to the page in the frame (the web constructor shows the
  // values the schema computes) and the page sets the manual inputs of the simulation back:
  // {type: "crab-sim", ports} out, {type: "crab-sim-set", port, value} in. Only this frame is heard.
  useEffect(() => {
    const send = () => {
      const f = simFrame();
      frame.current?.contentWindow?.postMessage({ type: "crab-sim", ports: f ? f.ports : null }, "*");
    };
    const unsubscribe = onSimFrame(send);
    const el = frame.current;
    el?.addEventListener("load", send);
    const onMessage = (ev: MessageEvent) => {
      const data = ev.data as { type?: string; port?: unknown; value?: unknown; code?: unknown; shift?: unknown } | null;
      // Ctrl+Z / Ctrl+Y typed inside the frame: the editor's own shortcut handler takes them.
      if (ev.source === frame.current?.contentWindow && data?.type === "crab-key" && typeof data.code === "string") {
        window.dispatchEvent(new KeyboardEvent("keydown", { code: data.code, key: data.code === "KeyZ" ? "z" : "y", ctrlKey: true, shiftKey: data.shift === true }));
        return;
      }
      if (ev.source !== frame.current?.contentWindow || data?.type !== "crab-sim-set") return;
      if (typeof data.port !== "string" || !simFrame()) return;
      const v = data.value;
      if (typeof v !== "boolean" && typeof v !== "number" && typeof v !== "string") return;
      // a port that is not set by hand is refused by the backend: nothing to show
      onSet(data.port, v);
    };
    window.addEventListener("message", onMessage);
    return () => {
      unsubscribe();
      el?.removeEventListener("load", send);
      window.removeEventListener("message", onMessage);
    };
  }, [url, reach, onSet]);

  // The constructor gets the view switches of the panels when it loads and tells its palette and
  // display back ({type: "crab-palette", title, items}, {type: "crab-display", id}).
  useEffect(() => {
    if (!designer) return;
    setDesignerTarget(() => frame.current?.contentWindow);
    const el = frame.current;
    const send = () => {
      const { edit, width } = designerView();
      sendToDesigner({ edit, width });
    };
    el?.addEventListener("load", send);
    const onMessage = (ev: MessageEvent) => {
      if (ev.source !== frame.current?.contentWindow) return;
      const data = ev.data as { type?: string; title?: unknown; items?: unknown; id?: unknown } | null;
      if (data?.type === "crab-palette" && Array.isArray(data.items)) {
        const items = data.items.filter(
          (i): i is PaletteItem => typeof i?.key === "string" && typeof i?.name === "string",
        );
        setFromDesigner({ palette: { title: String(data.title ?? ""), items } });
      } else if (data?.type === "crab-display") {
        setFromDesigner({ display: typeof data.id === "string" ? data.id : null });
      }
    };
    window.addEventListener("message", onMessage);
    return () => {
      el?.removeEventListener("load", send);
      window.removeEventListener("message", onMessage);
      setDesignerTarget(null);
      setFromDesigner({ palette: null, display: null });
    };
  }, [designer, url, reach]);

  // An edit made in the editor (a page setting, a widget property): the constructor reads the project again.
  const firstRevision = useRef(revision);
  useEffect(() => {
    if (designer && revision !== firstRevision.current) sendToDesigner({ reload: true });
  }, [designer, revision]);

  useEffect(() => {
    if (!browser) return;
    setReach("checking");
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), PROBE_MS);
    fetch(url, { mode: "no-cors", signal: ctrl.signal })
      .then(() => setReach("ok"))
      .catch(() => setReach("down"))
      .finally(() => clearTimeout(timer));
    return () => {
      clearTimeout(timer);
      ctrl.abort();
    };
  }, [url, browser, attempt]);

  if (reach === "down") {
    return (
      <main className="flex min-w-0 flex-1 items-center justify-center p-6">
        <div className="w-full max-w-md rounded-xl border border-border bg-card p-6 text-center text-card-foreground shadow-md">
          <div className="mb-2 text-sm font-medium">Страница не открылась</div>
          <p className="mb-4 text-sm text-muted-foreground">
            Запустите crablogic-web, чтобы открыть конструктор в браузере.
          </p>
          <p className="mb-4 break-all font-mono text-xs text-muted-foreground">{url}</p>
          <Button variant="outline" onClick={() => setAttempt((n) => n + 1)}>
            <RefreshCw />
            Повторить
          </Button>
        </div>
      </main>
    );
  }

  if (reach === "checking") {
    return (
      <main className="flex min-w-0 flex-1 items-center justify-center p-6 text-sm text-muted-foreground">
        Проверка страницы…
      </main>
    );
  }

  return (
    <main className="relative flex min-h-0 min-w-0 flex-1">
      <iframe ref={frame} src={url} title={path} className="h-full w-full flex-1 border-0 bg-background" />
      {designer && dragText && (
        // The frame gets no drag events from the panels: this layer catches the drop for it.
        <div
          className="absolute inset-0"
          onDragOver={(e) => {
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
          }}
          onDrop={(e) => {
            e.preventDefault();
            const r = frame.current?.getBoundingClientRect();
            if (!r) return;
            sendToDesigner({ drop: { text: dragText, x: e.clientX - r.left, y: e.clientY - r.top } });
          }}
        />
      )}
    </main>
  );
}
