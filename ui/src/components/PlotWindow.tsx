import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Pause, Pin, Play, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { compactPoints, computeRange, parseBound, sampleAt, type Sample } from "@/logic/plot";

type Frame = {
  online: boolean;
  now: number;
  traces: { name: string; digital: boolean; points: Sample[] }[];
};

type YInputs = { min: string; max: string };

const colors = ["#0284c7", "#0d9488", "#d97706", "#a855f7", "#e11d48"];
const format = (v?: number) => v == null ? "—" : Number(v.toPrecision(6)).toLocaleString("ru-RU", { maximumFractionDigits: 6 });
const formatAxis = (v: number) => v.toFixed(1).replace(".", ",");
/** Smooth trailing buffer behind the latest `plot_frame.now` so the axis glides between polls. */
const DISPLAY_DELAY_S = 0.2;
/** Adaptive redraw interval: smooth on short windows, gentle on CPU for 30-120 s windows. */
const smoothStepMs = (seconds: number) =>
  seconds <= 10 ? 100 : seconds <= 30 ? 180 : 400;

/** Crisp HiDPI HTML5 `<canvas>` renderer for one trace (avoids large SVG path DOM churn). */
function TraceCanvas({
  points,
  digital,
  now,
  seconds,
  lo,
  hi,
  color,
}: {
  points: Sample[];
  digital: boolean;
  now: number;
  seconds: number;
  lo: number;
  hi: number;
  color: string;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const sizeRef = useRef({ w: 0, h: 0, dpr: 1 });

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const draw = () => {
      const { w, h, dpr } = sizeRef.current;
      if (w <= 0 || h <= 0) return;
      const targetW = Math.max(1, Math.round(w * dpr));
      const targetH = Math.max(1, Math.round(h * dpr));
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      // Subtle grid matching the previous SVG lines.
      const gridColor = getComputedStyle(canvas).color || "currentColor";
      ctx.save();
      ctx.globalAlpha = 0.12;
      ctx.strokeStyle = gridColor;
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let i = 1; i <= 4; i++) {
        const gx = Math.round((w * i) / 5) + 0.5;
        ctx.moveTo(gx, 0);
        ctx.lineTo(gx, h);
      }
      for (const f of [0.1, 0.5, 0.9]) {
        const gy = Math.round(h * f) + 0.5;
        ctx.moveTo(0, gy);
        ctx.lineTo(w, gy);
      }
      ctx.stroke();
      ctx.restore();

      if (!points.length) return;
      const start = now - seconds;
      const xOf = (t: number) => ((t - start) * w) / seconds;
      const yOf = (v: number) => (hi === lo ? h * 0.5 : h * (0.9 - (0.8 * (v - lo)) / (hi - lo)));
      const cols = Math.max(100, Math.round(w));
      const sampled = points.length > cols * 1.5 ? compactPoints(points, digital, now, seconds, cols) : points;

      ctx.beginPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = 2;
      ctx.lineJoin = "round";
      let prevY = yOf(sampled[0][1]);
      ctx.moveTo(xOf(sampled[0][0]), prevY);
      for (let i = 1; i < sampled.length; i++) {
        const px = xOf(sampled[i][0]);
        const py = yOf(sampled[i][1]);
        if (digital) {
          ctx.lineTo(px, prevY);
          ctx.lineTo(px, py);
          prevY = py;
        } else {
          ctx.lineTo(px, py);
        }
      }
      if (digital) ctx.lineTo(w, prevY);
      ctx.stroke();
    };

    const rect = canvas.getBoundingClientRect();
    sizeRef.current = { w: rect.width, h: rect.height, dpr: window.devicePixelRatio || 1 };
    draw();

    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      sizeRef.current = {
        w: entry.contentRect.width,
        h: entry.contentRect.height,
        dpr: window.devicePixelRatio || 1,
      };
      draw();
    });
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [points, digital, now, seconds, lo, hi, color]);

  return <canvas ref={canvasRef} className="absolute size-full" />;
}

export function PlotWindow() {
  const [frame, setFrame] = useState<Frame>();
  const [seconds, setSeconds] = useState(10);
  const [pinned, setPinned] = useState(true);
  const [paused, setPaused] = useState(false);
  const [error, setError] = useState("");
  /** Marker positions stored as absolute timestamps (seconds) so zooming preserves them. */
  const [markers, setMarkers] = useState<number[]>([]);
  const [hoverTime, setHoverTime] = useState<number>();
  /** Optional manual Y-axis bounds keyed by trace name. */
  const [yBounds, setYBounds] = useState<Record<string, YInputs>>({});
  /** Smoothly advancing right edge of the chart when live (not paused). */
  const [smoothNow, setSmoothNow] = useState<number>();
  const clockRef = useRef<{ boardNow: number; hostNow: number } | null>(null);

  useEffect(() => {
    if (paused) return;
    let stopped = false, timer = 0;
    async function refresh() {
      try {
        const next = await invoke<Frame>("plot_frame", { seconds });
        if (!stopped) {
          clockRef.current = { boardNow: next.now, hostNow: performance.now() };
          setFrame(next);
          setError("");
        }
      } catch (e) {
        if (!stopped) setError(String(e));
      }
      if (!stopped) {
        const refreshMs = document.hidden ? 1000 : Math.max(150, Math.min(1000, seconds * 20));
        timer = window.setTimeout(refresh, refreshMs);
      }
    }
    void refresh();
    return () => { stopped = true; clearTimeout(timer); };
  }, [seconds, paused]);

  useEffect(() => {
    if (paused || !frame?.online) {
      setSmoothNow(undefined);
      return;
    }
    let timer = 0;
    let stopped = false;
    const step = smoothStepMs(seconds);
    const tick = () => {
      if (stopped) return;
      const anchor = clockRef.current;
      if (!document.hidden && anchor) {
        const estimated = anchor.boardNow + (performance.now() - anchor.hostNow) / 1000 - DISPLAY_DELAY_S;
        setSmoothNow(Math.min(anchor.boardNow, estimated));
      }
      timer = window.setTimeout(tick, document.hidden ? 1000 : step);
    };
    timer = window.setTimeout(tick, step);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [paused, frame?.online, seconds]);

  const now = paused ? (frame?.now ?? 0) : (smoothNow ?? frame?.now ?? 0);
  const start = now - seconds;
  const traces = useMemo(() => frame?.traces.map(trace => {
    const manual = yBounds[trace.name];
    const range = manual ? { min: parseBound(manual.min), max: parseBound(manual.max) } : undefined;
    return { ...trace, ...computeRange(trace.points, trace.digital, range) };
  }), [frame, yBounds]);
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
          {[2, 5, 10, 30, 60, 120].map(s => <option key={s} value={s}>{s} с</option>)}
        </select>
        <Button size="sm" variant="outline" onClick={() => { setPaused(!paused); setMarkers([]); }}>
          {paused ? <Play /> : <Pause />}{paused ? "Продолжить" : "Пауза"}
        </Button>
        <Button size="sm" variant={pinned ? "default" : "outline"} aria-pressed={pinned}
          onClick={() => void invoke("pin_plot", { pinned: !pinned }).then(() => setPinned(!pinned)).catch(e => setError(String(e)))}>
          <Pin />Поверх окон
        </Button>
      </header>
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        {!frame?.traces.length && <p className="m-auto max-w-sm p-6 text-center text-sm text-muted-foreground">
          В режиме отладки нажмите правой кнопкой на выход блока и выберите «Добавить на график».
        </p>}
        {traces?.map(({name, digital, points, lo, hi}, i) => {
          const color = colors[i % colors.length];
          const value = cursorTime == null ? points.at(-1)?.[1] : sampleAt(points, cursorTime);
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
            <div className="relative min-w-0 flex-1 cursor-crosshair overflow-hidden"
              onPointerMove={e => {
                const f = (e.clientX - e.currentTarget.getBoundingClientRect().left) / e.currentTarget.clientWidth;
                setHoverTime(start + f * seconds);
              }}
              onPointerLeave={() => setHoverTime(undefined)}
              onClick={e => {
                const f = (e.clientX - e.currentTarget.getBoundingClientRect().left) / e.currentTarget.clientWidth;
                const t = start + f * seconds;
                setPaused(true);
                setMarkers(old => old.length === 1 ? [old[0], t] : [t]);
              }}>
              <TraceCanvas
                points={points}
                digital={digital}
                now={now}
                seconds={seconds}
                lo={lo}
                hi={hi}
                color={color}
              />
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
      <div className="ml-44 flex justify-between px-1 py-1 tabular-nums text-muted-foreground">
        {[5,4,3,2,1,0].map(i => <span key={i}>{formatAxis(now - seconds*i/5)} с</span>)}
      </div>
      <footer className="flex items-center justify-between border-t px-3 py-2">
        <span>{markers.length === 2 ? "Δt = " + format(Math.abs(markers[1]-markers[0])*1000) + " мс" :
          markers.length ? "Укажите вторую точку" : "Два щелчка по графику — измерить интервал"}</span>
        {cursorTime != null && <span>Время {format(cursorTime)} с</span>}
      </footer>
    </main>
  );
}
