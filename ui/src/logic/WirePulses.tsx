import { createContext, memo, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { useReactFlow } from "@xyflow/react";
import { onSimFrame, simFrame } from "./simStore";
import { pulseDue, wirePulseTiming } from "./wirePulse";
import { liveRenderer, rgb } from "./liveRenderer";

type Wire = { source: string; path: string; color: string; offset?: number; speed?: number };
type Route = Wire & {
  previous: import("@crab/shared/api").SimPort | undefined;
  last: number;
  geometry?: ReturnType<typeof samplePath>;
  pulses: number[];
};
const Routes = createContext(new Set<Route>());

export function PulseProvider({ children }: { children: ReactNode }) {
  const [routes] = useState(() => new Set<Route>());
  return <Routes.Provider value={routes}>{children}</Routes.Provider>;
}

export const WirePulses = memo(function WirePulses({ source, path, color, offset, speed }: Wire) {
  const routes = useContext(Routes);
  useEffect(() => {
    const route: Route = {
      source,
      path,
      color,
      offset,
      speed,
      previous: simFrame()?.ports[source],
      last: -Infinity,
      pulses: [],
    };
    routes.add(route);
    return () => {
      routes.delete(route);
    };
  }, [routes, source, path, color, offset, speed]);
  return null;
});

// Sample once, outside the document, then interpolate without layout reads.
function samplePath(wire: Wire) {
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", wire.path);
  const length = path.getTotalLength();
  const segments = Math.min(8192, Math.max(1, Math.ceil(length / 4)));
  const xy = new Float32Array((segments + 1) * 2);
  for (let i = 0; i <= segments; i++) {
    const p = path.getPointAtLength((length * i) / segments);
    xy[2 * i] = p.x;
    xy[2 * i + 1] = p.y;
  }
  return { xy, segments, ...wirePulseTiming(length, wire.offset, wire.speed) };
}

export function FlowPulses() {
  const store = useReactFlow();
  return <PulseLayer viewport={store.getViewport} />;
}

export function PulseLayer({ viewport }: { viewport?: () => { x: number; y: number; zoom: number } }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const routes = useContext(Routes);
  useEffect(() => {
    const canvas = ref.current!;
    const surface = liveRenderer(canvas, true);
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const palette = new Map<string, number[]>();
    const theme = new MutationObserver(() => palette.clear());
    theme.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
    const colorOf = (color: string) => {
      let value = palette.get(color);
      if (!value) {
        const name = color.match(/^var\((--[^)]+)\)$/)?.[1];
        value = rgb(name ? getComputedStyle(canvas).getPropertyValue(name).trim() : color);
        palette.set(color, value);
      }
      return value;
    };
    let data = new Float32Array(1024);
    let timer: number | undefined;
    const stop = () => {
      if (timer !== undefined) cancelAnimationFrame(timer);
      timer = undefined;
    };
    const clear = () => {
      stop();
      for (const route of routes) {
        route.pulses.length = 0;
        route.last = -Infinity;
      }
      surface.begin(canvas.clientWidth, canvas.clientHeight);
    };
    const draw = () => {
      const now = performance.now();
      const { x, y, zoom: z } = viewport?.() ?? { x: 0, y: 0, zoom: 1 };
      const w = canvas.clientWidth,
        h = canvas.clientHeight;
      let active = false,
        k = 0;
      for (const route of routes) {
        if (!route.geometry || !route.pulses.length) continue;
        const { duration, xy, segments } = route.geometry;
        while (route.pulses.length && now >= route.pulses[0] + duration) route.pulses.shift();
        if (!route.pulses.length) continue;
        active = true;
        for (const begin of route.pulses) {
          if (begin > now) break;
          const p = ((now - begin) / duration) * segments;
          const i = Math.min(segments - 1, Math.floor(p));
          const f = p - i;
          const a = x + z * (xy[2 * i] * (1 - f) + xy[2 * i + 2] * f);
          const b = y + z * (xy[2 * i + 1] * (1 - f) + xy[2 * i + 3] * f);
          if (a < -10 || b < -10 || a > w + 10 || b > h + 10) continue;
          if (k + 5 > data.length) {
            const larger = new Float32Array(data.length * 2);
            larger.set(data);
            data = larger;
          }
          data[k++] = a;
          data[k++] = b;
          data.set(colorOf(route.color), k);
          k += 3;
        }
      }
      surface.begin(w, h);
      if (k) surface.points(data, k / 5, 7.5 * z);
      timer = active ? requestAnimationFrame(draw) : undefined;
    };
    const unsubscribe = onSimFrame(() => {
      const frame = simFrame();
      if (!frame) {
        clear();
        return;
      }
      const now = performance.now();
      for (const route of routes) {
        const value = frame.ports[route.source];
        if (!value) {
          route.pulses.length = 0;
          route.last = -Infinity;
        } else if (!document.hidden && !motion.matches) {
          const times = value.pulseTimes ?? (pulseDue(route.previous, value, now - route.last) ? [now] : []);
          for (const time of times) {
            if (time <= route.last) continue;
            route.geometry ??= samplePath(route);
            route.pulses.push(time + route.geometry.delay);
            route.last = time;
            timer ??= requestAnimationFrame(draw);
          }
        }
        route.previous = value;
      }
    });
    document.addEventListener("visibilitychange", clear);
    motion.addEventListener("change", clear);
    return () => {
      stop();
      unsubscribe();
      document.removeEventListener("visibilitychange", clear);
      motion.removeEventListener("change", clear);
      theme.disconnect();
      surface.dispose();
    };
  }, [routes, viewport]);
  return <canvas ref={ref} aria-hidden className="pointer-events-none absolute inset-0 z-[3] size-full" />;
}
