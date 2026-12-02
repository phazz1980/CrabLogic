import { useState } from "react";
import { Pause, Play, SkipBack, StepForward } from "lucide-react";
import type { SimAction, SimFrame } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { normalizeStepMs, SIM_STEP_DEFAULT_MS, SIM_STEP_MAX_MS, SIM_STEP_MIN_MS } from "@crab/shared/logic/simFormat";

/** Speeds of the simulation, as the backend takes them. */
const SPEEDS = [0.1, 1, 10, 100];

export interface SimBarProps {
  frame: SimFrame;
  onControl: (action: SimAction, stepMs?: number) => void;
  onSpeed: (speed: number) => void;
}

/** Strip above the logic canvas while the simulation runs: run, pause, step, reset, speed, time, notes. */
export function SimBar({ frame, onControl, onSpeed }: SimBarProps) {
  const [stepText, setStepText] = useState(String(SIM_STEP_DEFAULT_MS));
  const last = frame.notes.length > 0 ? frame.notes[frame.notes.length - 1] : null;

  const step = () => onControl("step", normalizeStepMs(Number(stepText)));

  return (
    <div
      role="toolbar"
      aria-label="Симуляция"
      className="flex flex-wrap items-center gap-2 border-b border-border bg-card px-2 py-1.5 text-sm"
    >
      {frame.running ? (
        <Button size="sm" variant="default" onClick={() => onControl("pause")}>
          <Pause />
          Пауза
        </Button>
      ) : (
        <Button size="sm" variant="default" onClick={() => onControl("run")}>
          <Play />
          Пуск
        </Button>
      )}

      <div className="flex items-center gap-1">
        <Button size="sm" variant="outline" onClick={step} disabled={frame.running}>
          <StepForward />
          Шаг
        </Button>
        <input
          type="number"
          aria-label="Шаг, мс"
          min={SIM_STEP_MIN_MS}
          max={SIM_STEP_MAX_MS}
          value={stepText}
          onChange={(e) => setStepText(e.target.value)}
          onBlur={() => setStepText(String(normalizeStepMs(Number(stepText))))}
          className="h-8 w-20 rounded-md border border-input bg-background px-2 text-sm text-foreground"
        />
        <span className="text-muted-foreground">мс</span>
      </div>

      <Button size="sm" variant="outline" onClick={() => onControl("reset")}>
        <SkipBack />
        Сначала
      </Button>

      <div role="group" aria-label="Скорость" className="flex items-center gap-1">
        {SPEEDS.map((s) => {
          const selected = frame.speed === s;
          return (
            <Button
              key={s}
              size="sm"
              variant={selected ? "default" : "outline"}
              aria-pressed={selected}
              onClick={() => onSpeed(s)}
            >
              {`×${s}`}
            </Button>
          );
        })}
      </div>

      <span className="tabular-nums">{`Время: ${(frame.time_ms / 1000).toFixed(1)} с`}</span>

      {last !== null && (
        <span
          className="ml-auto min-w-0 truncate text-destructive"
          title={frame.notes.join("\n")}
        >
          {last}
        </span>
      )}
    </div>
  );
}
