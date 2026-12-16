import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { onSimFrame, simFrame } from "./simStore";
import { pulseDue, wirePulseTiming } from "./wirePulse";

interface Pulse {
  id: number;
  delay: number;
  duration: number;
}

function PulseSprite({ pulse: { delay, duration }, path, color }: { pulse: Pulse; path: string; color: string }) {
  const show = useRef<SVGSetElement>(null);
  const move = useRef<SVGAnimateMotionElement>(null);
  useLayoutEffect(() => {
    // SMIL's numeric begin is relative to the SVG clock, not to this element's insertion.
    show.current?.beginElementAt(delay / 1000);
    move.current?.beginElementAt(delay / 1000);
  }, [delay]);
  return (
    <g visibility="hidden">
      <set ref={show} attributeName="visibility" to="visible" begin="indefinite" dur={`${duration}ms`} />
      <animateMotion ref={move} begin="indefinite" dur={`${duration}ms`} path={path} calcMode="paced" />
      <circle r={5} fill={color} opacity={0.34} />
      <circle r={2.4} fill={color} />
      <circle r={1.25} fill="white" />
    </g>
  );
}

/** A separate SVG overlay; the sampled state never changes the base wire's appearance. */
export function WirePulses({ source, path, color, offset, speed }: {
  source: string;
  path: string;
  color: string;
  offset?: number;
  speed?: number;
}) {
  const [pulses, setPulses] = useState<Pulse[]>([]);
  const measure = useRef<SVGPathElement>(null);
  const seq = useRef(0);
  useEffect(() => {
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    let previous = simFrame()?.ports[source];
    let lastPulse = -Infinity;
    const timers = new Set<ReturnType<typeof setTimeout>>();
    const clear = () => {
      for (const timer of timers) clearTimeout(timer);
      timers.clear();
      lastPulse = -Infinity;
      setPulses((old) => old.length ? [] : old);
    };
    const unsubscribe = onSimFrame(() => {
      const value = simFrame()?.ports[source];
      const now = performance.now();
      if (!value || motion.matches) {
        if (previous) clear();
      } else if (pulseDue(previous, value, now - lastPulse)) {
        const len = measure.current?.getTotalLength() ?? 0;
        if (len > 0) {
          lastPulse = now;
          const pulse = { id: ++seq.current, ...wirePulseTiming(len, offset, speed) };
          setPulses((old) => [...old, pulse]);
          const timer = setTimeout(() => {
            timers.delete(timer);
            setPulses((old) => old.filter(({ id }) => id !== pulse.id));
          }, pulse.delay + pulse.duration + 50);
          timers.add(timer);
        }
      }
      previous = value;
    });
    motion.addEventListener("change", clear);
    return () => {
      unsubscribe();
      motion.removeEventListener("change", clear);
      clear();
    };
  }, [source, path, offset, speed]);

  return (
    <g aria-hidden="true" pointerEvents="none" className="crab-wire-pulses">
      <path ref={measure} d={path} fill="none" stroke="none" />
      {pulses.map((pulse) => <PulseSprite key={pulse.id} pulse={pulse} path={path} color={color} />)}
    </g>
  );
}
