import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Pause, Pin, Play, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { plotLine, sampleAt, type Sample } from "@/logic/plot";

type Frame = {
  online: boolean;
  now: number;
  traces: { name: string; digital: boolean; points: Sample[] }[];
};

const colors = ["#0284c7", "#0d9488", "#d97706", "#a855f7", "#e11d48"];
const format = (v?: number) => v == null ? "—" : Number(v.toPrecision(6)).toLocaleString("ru-RU", { maximumFractionDigits: 6 });

export function PlotWindow() {
  const [frame, setFrame] = useState<Frame>();
  const [seconds, setSeconds] = useState(10);
  const [pinned, setPinned] = useState(true);
  const [paused, setPaused] = useState(false);
  const [error, setError] = useState("");
  const [markers, setMarkers] = useState<number[]>([]);
  const [hover, setHover] = useState<number>();
  useEffect(() => {
    if (paused) return;
    let stopped = false, timer = 0;
    async function refresh() {
      try {
        const next = await invoke<Frame>("plot_frame", { seconds });
        if (!stopped) {
          setFrame(next);
          setError("");
        }
      } catch (e) {
        if (!stopped) setError(String(e));
      }
      if (!stopped) timer = window.setTimeout(refresh, document.hidden ? 1000 : 150);
    }
    void refresh();
    return () => { stopped = true; clearTimeout(timer); };
  }, [seconds, paused]);

  const now = frame?.now ?? 0;
  const traces = useMemo(() => frame?.traces.map(trace => ({
    ...trace, ...plotLine(trace.points, trace.digital, now, seconds),
  })), [frame, now, seconds]);
  const cursor = hover ?? markers.at(-1);
  const state = error || (paused ? "Пауза" : frame?.online ? "На связи" : "Нет связи");
  return (
    <main className="flex h-screen flex-col bg-background text-xs text-foreground">
      <header className="flex items-center gap-2 border-b px-3 py-2">
        <strong className="truncate" role="status">{state}</strong>
        <select aria-label="Интервал" className="ml-auto rounded border bg-background p-1.5" value={seconds}
          onChange={(e) => { setSeconds(Number(e.target.value)); setMarkers([]); setPaused(false); }}>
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
        {traces?.map(({name, digital, points, path, lo, hi}, i) => {
          const color = colors[i % colors.length];
          const value = cursor == null ? points.at(-1)?.[1] : sampleAt(points, now - seconds + cursor * seconds);
          return <section key={name} className="flex min-h-28 flex-1 border-b">
            <div className="flex w-40 shrink-0 flex-col justify-center gap-1 border-r p-3">
              <div className="flex items-center gap-1">
                <span className="truncate font-medium" title={name}>{name}</span>
                <button className="ml-auto rounded p-1 hover:bg-accent" title="Убрать сигнал" aria-label={"Убрать " + name}
                  onClick={() => void invoke("remove_plot", {port: name}).then(() =>
                    setFrame(f => f && {...f, traces: f.traces.filter(t => t.name !== name)})).catch(e => setError(String(e)))}>
                  <X className="size-3.5" />
                </button>
              </div>
              <strong style={{color}} className="text-lg tabular-nums">{format(value)}</strong>
              <span className="text-muted-foreground">{digital ? "Логический" : points.length ? format(lo) + " … " + format(hi) : "Нет данных"}</span>
            </div>
            <div className="relative min-w-0 flex-1 cursor-crosshair overflow-hidden"
              onPointerMove={e => setHover((e.clientX - e.currentTarget.getBoundingClientRect().left) / e.currentTarget.clientWidth)}
              onPointerLeave={() => setHover(undefined)}
              onClick={e => {
                const x = (e.clientX - e.currentTarget.getBoundingClientRect().left) / e.currentTarget.clientWidth;
                setPaused(true);
                setMarkers(old => old.length === 1 ? [old[0], x] : [x]);
              }}>
              <svg className="absolute size-full" viewBox="0 0 1000 100" preserveAspectRatio="none">
                <path d="M200 0V100M400 0V100M600 0V100M800 0V100M0 10H1000M0 50H1000M0 90H1000" stroke="currentColor" opacity=".12" vectorEffect="non-scaling-stroke" />
                <path d={path} fill="none" stroke={color} strokeWidth="2" vectorEffect="non-scaling-stroke" />
              </svg>
              {!path && <span className="absolute inset-0 grid place-items-center text-muted-foreground">Нет отсчётов</span>}
              {hover != null && <span className="absolute inset-y-0 border-l border-dashed" style={{left: hover*100+"%"}} />}
              {markers.map((x,k) => <span key={k} className="absolute inset-y-0 border-l border-amber-500 pl-1 font-bold text-amber-600" style={{left: x*100+"%"}}>{k ? "B" : "A"}</span>)}
            </div>
          </section>;
        })}
      </div>
      <div className="ml-40 flex justify-between px-1 py-1 tabular-nums text-muted-foreground">
        {[5,4,3,2,1,0].map(i => <span key={i}>{format(now - seconds*i/5)} с</span>)}
      </div>
      <footer className="flex items-center justify-between border-t px-3 py-2">
        <span>{markers.length === 2 ? "Δt = " + format(Math.abs(markers[1]-markers[0])*seconds*1000) + " мс" :
          markers.length ? "Укажите вторую точку" : "Два щелчка по графику — измерить интервал"}</span>
        {cursor != null && <span>Время {format(now - seconds + cursor*seconds)} с</span>}
      </footer>
    </main>
  );
}
