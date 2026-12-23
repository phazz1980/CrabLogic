import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Pause, Pin, Play, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { compactPoints, computeRange, parseBound, sampleAt, type Sample } from "@/logic/plot";

import { advancePlotTime, PLOT_DELAY, PlotHistory, type PlotFrame as Frame } from "@/logic/plotRing";
import { liveRenderer } from "@/logic/liveRenderer";

type YInputs = { min: string; max: string };

const colors = ["#0284c7", "#0d9488", "#d97706", "#a855f7", "#e11d48"];
const format = (v?: number) => v == null ? "—" : Number(v.toPrecision(6)).toLocaleString("ru-RU", { maximumFractionDigits: 6 });
const intervals = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 30, 60, 120];
const formatAxis = (v: number, seconds: number) => v.toFixed(seconds < 0.5 ? 3 : seconds < 5 ? 2 : 1).replace(".", ",");
type Trace = { points: Sample[]; digital: boolean; lo: number; hi: number };

function TraceCanvas({ traces, now, seconds }: { traces?: Trace[]; now: number; seconds: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const renderer = useRef<ReturnType<typeof liveRenderer> | null>(null);
  const vertices = useRef(new Float32Array(0));
  const [revision, resize] = useState(0);
  useLayoutEffect(() => {
    const canvas = ref.current!;
    const scroll = canvas.previousElementSibling!;
    const invalidate = () => resize(n => n + 1);
    renderer.current = liveRenderer(canvas, false);
    const observer = new ResizeObserver(invalidate);
    observer.observe(scroll);
    scroll.addEventListener("scroll", invalidate);
    canvas.addEventListener("webglcontextrestored", invalidate);
    return () => {
      observer.disconnect();
      scroll.removeEventListener("scroll", invalidate);
      canvas.removeEventListener("webglcontextrestored", invalidate);
      renderer.current?.dispose();
    };
  }, []);
  useLayoutEffect(() => {
    const canvas = ref.current!;
    const surface = renderer.current!;
    const scroll = canvas.previousElementSibling!;
    const rows = scroll.querySelectorAll<HTMLElement>("[data-trace]");
    const first = rows[0];
    const rect = scroll.getBoundingClientRect();
    const w = first?.clientWidth ?? 0;
    const h = scroll.clientHeight;
    if (!w || !h) {
      canvas.width = 0;
      return;
    }
    canvas.style.width = w + "px";
    surface.begin(w, h);
    const start = now - seconds;
    rows.forEach((row, i) => {
      const trace = traces?.[i];
      if (!trace?.points.length) return;
      const { points, digital, lo, hi } = trace;
      const box = row.getBoundingClientRect();
      const top = box.top - rect.top;
      if (top >= h || top + box.height <= 0) return;
      const samples = points.length > w * 1.5 ? compactPoints(points, digital, now, seconds, w) : points;
      const n = samples.length * 4 + 2;
      if (vertices.current.length < n) vertices.current = new Float32Array(n * 2);
      const data = vertices.current;
      let k = 0;
      for (const [t, value] of samples) {
        const x = (t - start) * w / seconds;
        if (digital && k) {
          data[k] = x;
          data[k+1] = data[k-1];
          k += 2;
        }
        data[k++] = x;
        data[k++] = top + box.height * (hi === lo ? 0.5 : 0.9 - 0.8 * (value - lo) / (hi - lo));
      }
      if (digital && k) {
        data[k] = w;
        data[k+1] = data[k-1];
        k += 2;
      }
      surface.line(data, k/2, colors[i % colors.length], top, box.height);
    });
  }, [traces, now, seconds, revision]);
  return <canvas aria-hidden ref={ref} className="pointer-events-none absolute left-44 top-0 h-full" />;
}

export function PlotWindow() {
  const [frame, setFrame] = useState<Frame>();
  const [seconds, setSeconds] = useState(10);
  const [pinned, setPinned] = useState(true);
  const [paused, setPaused] = useState(false);
  const [error, setError] = useState("");
  /** Marker positions stored as absolute timestamps (seconds) so zooming preserves them. */
  const [markers, setMarkers] = useState<number[]>([]);
  const [hoverFraction, setHoverFraction] = useState<number>();
  /** Optional manual Y-axis bounds keyed by trace name. */
  const [yBounds, setYBounds] = useState<Record<string, YInputs>>({});
  const [hidden, setHidden] = useState(document.hidden);
  useEffect(() => {
    const update = () => setHidden(document.hidden);
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, []);

  const [playTime, setNow] = useState(0);
  const latest = useRef(0);
  const session = useRef<number | undefined>(undefined);
  const playing = !paused && !hidden && !error && frame?.online && !!frame.traces.length;
  useEffect(() => {
    if (!playing) return;
    let last = performance.now();
    let id: number;
    const tick = (clock: number) => {
      const elapsed = (clock - last) / 1000;
      last = clock;
      setNow(t => advancePlotTime(t, latest.current, elapsed));
      id = requestAnimationFrame(tick);
    };
    id = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(id);
  }, [playing]);
  const plot = useRef<HTMLDivElement>(null);
  const [end, setEnd] = useState<number>();
  useEffect(() => {
    const root = plot.current!;
    function zoom(e: WheelEvent) {
      const row = e.target instanceof Element && e.target.closest("[data-trace]");
      if (!row || !e.deltaY) return;
      e.preventDefault();
      const bounds = row.getBoundingClientRect();
      const f = (e.clientX - bounds.left) / bounds.width;
      const delta = e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 300 : 1);
      const factor = Math.exp(Math.max(-0.5, Math.min(0.5, delta * 0.0015)));
      const next = Math.max(0.01, Math.min(120, seconds * factor));
      if (paused && frame) {
        setEnd(Math.min(frame.now, (end ?? playTime) + (next - seconds) * (1 - f)));
      }
      setHoverFraction(f);
      setSeconds(next);
    }
    root.addEventListener("wheel", zoom, { passive: false });
    return () => root.removeEventListener("wheel", zoom);
  }, [seconds, paused, end, frame, playTime]);

  // Keep the IPC window integral and stable during fine zoom.
  const bufferSeconds = seconds <= 10 ? 11 : seconds <= 30 ? 31 : 120;
  const history = useMemo(() => new PlotHistory(), [bufferSeconds]);
  useEffect(() => {
    if (paused || hidden) return;
    let stopped = false, timer = 0;
    async function refresh() {
      try {
        const next = await invoke<Frame>("plot_frame", history.request(bufferSeconds));
        if (!stopped) {
          if (next.session !== session.current || next.now < latest.current || !latest.current) {
            setNow(Math.max(0, next.now - PLOT_DELAY));
          }
          session.current = next.session;
          latest.current = next.now;
          // A dev window may hot-reload before its Rust process is restarted.
          // The backend caps requests at 120 s. Keep playback headroom locally too.
          setFrame(next.session == null ? next : history.merge(next, bufferSeconds === 120 ? 121 : bufferSeconds));
          setError("");
        }
      } catch (e) {
        if (!stopped) setError(String(e));
      }
      if (!stopped) {
        const refreshMs = bufferSeconds === 11 ? 50 : 150;
        timer = window.setTimeout(refresh, refreshMs);
      }
    }
    void refresh();
    return () => { stopped = true; clearTimeout(timer); };
  }, [bufferSeconds, paused, hidden, history]);

  const now = paused ? end ?? playTime : playTime;
  const hoverTime = hoverFraction == null ? undefined : now - seconds * (1 - hoverFraction);
  const start = now - seconds;
  const traces = useMemo(() => frame?.traces.map(trace => {
    const manual = yBounds[trace.name];
    const range = manual ? { min: parseBound(manual.min), max: parseBound(manual.max) } : undefined;
    const all = trace.points;
    let first = 0, last = all.length;
    while (first + 1 < last && all[first + 1][0] <= start) first++;
    while (last > first && all[last - 1][0] > now) last--;
    const points = all.slice(first, last);
    return { ...trace, points, ...computeRange(points, trace.digital, range) };
  }), [frame, yBounds, start, now]);
  const cursorTime = hoverTime ?? markers.at(-1);
  const fracOf = (t: number) => (t - start) / seconds;
  const state = error || (paused ? "Пауза" : frame?.online ? "На связи" : "Нет связи");
  const setBound = (name: string, field: "min" | "max", value: string) =>
    setYBounds(prev => ({
      ...prev,
      [name]: { min: prev[name]?.min ?? "", max: prev[name]?.max ?? "", [field]: value },
    }));
  const clearBounds = (name: string) =>
    setYBounds(prev => {
      const next = { ...prev };
      delete next[name];
      return next;
    });
  return (
    <main className="flex h-screen flex-col bg-background text-xs text-foreground">
      <header className="flex items-center gap-2 border-b px-3 py-2">
        <strong className="truncate" role="status">{state}</strong>
        <select aria-label="Интервал" className="ml-auto rounded border bg-background p-1.5" value={seconds}
          onChange={(e) => { setSeconds(Number(e.target.value)); }}>
          {(intervals.includes(seconds) ? intervals : [seconds, ...intervals]).map(s =>
            <option key={s} value={s}>{s < 1 ? format(s * 1000) + " мс" : format(s) + " с"}</option>)}
        </select>
        <Button size="sm" variant="outline" onClick={() => { setEnd(undefined); setPaused(!paused); setMarkers([]); }}>
          {paused ? <Play /> : <Pause />}{paused ? "Продолжить" : "Пауза"}
        </Button>
        <Button size="sm" variant={pinned ? "default" : "outline"} aria-pressed={pinned}
          onClick={() => void invoke("pin_plot", { pinned: !pinned }).then(() => setPinned(!pinned)).catch(e => setError(String(e)))}>
          <Pin />Поверх окон
        </Button>
      </header>
      <div className="relative min-h-0 flex-1">
      <div ref={plot} className="flex h-full flex-col overflow-y-auto">
        {!frame?.traces.length && <p className="m-auto max-w-sm p-6 text-center text-sm text-muted-foreground">
          В режиме отладки нажмите правой кнопкой на выход блока и выберите «Добавить на график».
        </p>}
        {traces?.map(({name, digital, points, lo, hi}, i) => {
          const color = colors[i % colors.length];
          const value = sampleAt(points, cursorTime ?? now);
          const vA = markers.length === 2 ? sampleAt(points, markers[0]) : undefined;
          const vB = markers.length === 2 ? sampleAt(points, markers[1]) : undefined;
          const deltaY = vA != null && vB != null ? vB - vA : undefined;
          const manual = yBounds[name];
          const hasManual = Boolean(manual && (manual.min.trim() || manual.max.trim()));
          return <section key={name} className="flex min-h-28 flex-1 border-b">
            <div className="flex w-44 shrink-0 flex-col justify-center gap-1 border-r p-3">
              <div className="flex items-center gap-1">
                <span className="truncate font-medium" title={name}>{name}</span>
                <button className="ml-auto rounded p-1 hover:bg-accent" title="Убрать сигнал" aria-label={"Убрать " + name}
                  onClick={() => void invoke("remove_plot", {port: name}).then(() =>
                    setFrame(f => f && {...f, traces: f.traces.filter(t => t.name !== name)})).catch(e => setError(String(e)))}>
                  <X className="size-3.5" />
                </button>
              </div>
              <strong style={{color}} className="text-lg tabular-nums">{format(value)}</strong>
              {deltaY != null && (
                <span className="text-[11px] tabular-nums text-amber-600">ΔY = {deltaY >= 0 ? "+" : ""}{format(deltaY)}</span>
              )}
              <span className="text-muted-foreground">{digital ? "Логический" : points.length ? format(lo) + " … " + format(hi) : "Нет данных"}</span>
              {!digital && (
                <div className="flex items-center gap-1 pt-0.5">
                  <input
                    aria-label={"Минимум Y для " + name}
                    placeholder="min"
                    className="h-5 w-14 rounded border bg-background px-1 text-[11px] tabular-nums"
                    value={manual?.min ?? ""}
                    onChange={(e) => setBound(name, "min", e.target.value)}
                  />
                  <input
                    aria-label={"Максимум Y для " + name}
                    placeholder="max"
                    className="h-5 w-14 rounded border bg-background px-1 text-[11px] tabular-nums"
                    value={manual?.max ?? ""}
                    onChange={(e) => setBound(name, "max", e.target.value)}
                  />
                  {hasManual && (
                    <button
                      className="rounded px-1 text-[11px] text-muted-foreground hover:bg-accent"
                      title="Автомасштаб по Y"
                      aria-label={"Сбросить масштаб Y для " + name}
                      onClick={() => clearBounds(name)}>
                      ×
                    </button>
                  )}
                </div>
              )}
            </div>
            <div data-trace className="relative min-w-0 flex-1 cursor-crosshair overflow-hidden"
              onPointerMove={e => {
                const f = (e.clientX - e.currentTarget.getBoundingClientRect().left) / e.currentTarget.clientWidth;
                setHoverFraction(f);
              }}
              onPointerLeave={() => setHoverFraction(undefined)}
              onClick={e => {
                const f = (e.clientX - e.currentTarget.getBoundingClientRect().left) / e.currentTarget.clientWidth;
                const t = start + f * seconds;
                setPaused(true);
                setMarkers(old => old.length === 1 ? [old[0], t] : [t]);
              }}>
              {[20,40,60,80].map(x => <span key={x} className="absolute inset-y-0 border-l opacity-15" style={{left:x+"%"}} />)}
              {[10,50,90].map(y => <span key={y} className="absolute inset-x-0 border-t opacity-15" style={{top:y+"%"}} />)}
              {!points.length && <span className="absolute inset-0 grid place-items-center text-muted-foreground">Нет отсчётов</span>}
              {hoverTime != null && fracOf(hoverTime) >= 0 && fracOf(hoverTime) <= 1 && (
                <span className="absolute inset-y-0 border-l border-dashed" style={{left: fracOf(hoverTime)*100+"%"}} />
              )}
              {markers.map((t, k) => {
                const f = fracOf(t);
                if (f < 0 || f > 1) return null;
                return <span key={k} className="absolute inset-y-0 border-l border-amber-500 pl-1 font-bold text-amber-600" style={{left: f*100+"%"}}>{k ? "B" : "A"}</span>;
              })}
            </div>
          </section>;
        })}
      </div>
      <TraceCanvas traces={traces} now={now} seconds={seconds} />
      </div>
      <div className="ml-44 flex justify-between px-1 py-1 tabular-nums text-muted-foreground">
        {[5,4,3,2,1,0].map(i => <span key={i}>{formatAxis(now - seconds*i/5, seconds)} с</span>)}
      </div>
      <footer className="flex items-center justify-between border-t px-3 py-2">
        <span>{markers.length === 2 ? "Δt = " + format(Math.abs(markers[1]-markers[0])*1000) + " мс" :
          markers.length ? "Укажите вторую точку" : "Колесо — масштаб времени, два щелчка — измерить интервал"}</span>
        {cursorTime != null && <span>Время {format(cursorTime)} с</span>}
      </footer>
    </main>
  );
}
