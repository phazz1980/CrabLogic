import { createRoot } from "react-dom/client";
import { PlotWindow } from "./src/components/PlotWindow";
import * as wires from "./src/logic/WirePulses";
import { setSimFrame } from "./src/logic/simStore";
import "./src/index.css";

let dots = 0,
  lines = 0;
const proto = WebGL2RenderingContext.prototype;
const draw = proto.drawArrays,
  line = proto.drawArraysInstanced;
proto.drawArrays = function (...args) {
  dots = args[2];
  return draw.apply(this, args);
};
proto.drawArraysInstanced = function (...args) {
  lines++;
  return line.apply(this, args);
};
const paths = Array.from({ length: 120 }, (_, i) => {
  const y = 6 + i * 6;
  return <wires.WirePulses key={i} source={String(i)} path={`M5 ${y} H250 V${y + 3} H590`} color="#0284c7" />;
});
let time = 10000,
  frames = 0,
  bytes = 0,
  ticks = 0;
window.__TAURI_INTERNALS__ = {
  invoke: async (_, args) => {
    time += 60;
    const traces = Array.from({ length: 5 }, (_, i) => {
      const name = "trace" + i,
        digital = i === 0;
      const start = args.cursors?.[name] ?? time - 3000;
      const points = Array.from({ length: time - start }, (_, j) => {
        const t = start + j + 1;
        return [t / 300, digital ? t % 2 : Math.sin(t / (10 + i))];
      });
      return { name, digital, points, cursor: time, reset: start === time - 3000 };
    });
    const json = JSON.stringify({ now: time / 300, online: true, traces, session: 1 });
    bytes += json.length;
    frames++;
    return JSON.parse(json);
  },
};
const Layer = wires["PulseLayer"];
createRoot(document.getElementById("root")).render(
  <>
    <div style={{ position: "absolute", width: 600, height: 730 }}>
      <svg width={600} height={730}>
        {paths}
      </svg>
      {Layer && <Layer />}
    </div>
    <div style={{ marginLeft: 600 }}>
      <PlotWindow />
    </div>
  </>,
);
setInterval(() => {
  ticks++;
  setSimFrame({ ports: Object.fromEntries(paths.map((_, i) => [i, { value: ticks }])) });
}, 100);
setInterval(() => {
  const canvases = [...document.querySelectorAll("canvas")];
  const gl = canvases[0]?.getContext("webgl2");
  const info = gl?.getExtension("WEBGL_debug_renderer_info");
  fetch("/stats", {
    method: "POST",
    body: JSON.stringify({
      frames,
      bytes,
      ticks,
      canvases: canvases.length,
      dots: dots || document.querySelectorAll("circle").length,
      lines,
      sizes: canvases.map((c) => [c.width, c.height, c.getContext("webgl2")?.getError()]),
      fallback:
        !gl &&
        canvases.every((c) =>
          c
            .getContext("2d")
            ?.getImageData(0, 0, c.width, c.height)
            .data.some((x) => x !== 0),
        ),
      gpu: info && gl.getParameter(info.UNMASKED_RENDERER_WEBGL),
    }),
  });
}, 1000);
