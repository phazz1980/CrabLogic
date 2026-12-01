import type { ReactNode } from "react";
import {
  ChartColumn,
  Cpu,
  Globe,
  Library,
  Link as LinkIcon,
  RotateCw,
  Save,
  Settings,
  Timer,
  Wifi,
  type LucideIcon,
} from "lucide-react";
import type { Glyph, IconName } from "@crab/shared/logic/glyphs";

const ICONS: Record<IconName, LucideIcon> = {
  save: Save,
  chart: ChartColumn,
  refresh: RotateCw,
  timer: Timer,
  wifi: Wifi,
  link: LinkIcon,
  settings: Settings,
  globe: Globe,
  cpu: Cpu,
  library: Library,
};

/** Font size of a symbol in the 24-unit box, smaller for longer symbols. */
function symbolSize(chars: number): number {
  if (chars <= 1) return 15;
  if (chars === 2) return 12;
  if (chars === 3) return 9.6;
  return 8;
}

/**
 * Icon of a library block, drawn like the egui editor: a rounded frame with a symbol, a waveform,
 * a thermometer, a screen; or a plain icon of the set.
 */
export function BlockGlyph({ glyph, size = 22 }: { glyph: Glyph; size?: number }) {
  if (glyph.kind === "icon") {
    const Icon = ICONS[glyph.icon];
    return (
      <span
        className="inline-flex shrink-0 items-center justify-center text-(--md-on-surface)"
        style={{ width: size, height: size }}
        aria-hidden
      >
        <Icon width={size * 0.84} height={size * 0.84} />
      </span>
    );
  }

  const frame = { stroke: "var(--md-primary)", fill: "none", strokeWidth: 1.2 };
  const ink = { stroke: "var(--md-on-surface)", fill: "none", strokeWidth: 1.6 };

  let content: ReactNode = null;
  switch (glyph.kind) {
    case "text":
      content = (
        <text
          x={12}
          y={12.5}
          textAnchor="middle"
          dominantBaseline="central"
          style={{ fill: "var(--md-on-surface)", fontSize: symbolSize(glyph.text.length), fontWeight: 500 }}
        >
          {glyph.text}
        </text>
      );
      break;
    case "not":
      content = (
        <>
          <text
            x={10.5}
            y={12.5}
            textAnchor="middle"
            dominantBaseline="central"
            style={{ fill: "var(--md-on-surface)", fontSize: 15, fontWeight: 500 }}
          >
            1
          </text>
          <circle cx={19.5} cy={12} r={1.9} {...frame} />
        </>
      );
      break;
    case "edge": {
      const paths: Record<string, string> = {
        rising: "M5 16 H11 V8 H19",
        falling: "M5 8 H11 V16 H19",
        pulse: "M4 16 H8 V8 H16 V16 H20",
        square: "M4 16 V8 H8 V16 H12 V8 H16 V16 H20 V8",
      };
      content = <path d={paths[glyph.edge]} {...ink} />;
      break;
    }
    case "thermo":
      content = (
        <>
          <path d="M10.5 15 V6.5 M13.5 15 V6.5" {...ink} />
          <circle cx={12} cy={6.5} r={1.5} {...ink} />
          <circle cx={12} cy={17} r={3} style={{ fill: "var(--md-on-surface)" }} />
        </>
      );
      break;
    case "screen":
      content = (
        <>
          <rect x={6} y={7} width={12} height={8} rx={1} {...ink} />
          <path d="M10 18 H14 M12 15 V18" {...ink} />
        </>
      );
      break;
  }

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      className="shrink-0"
      aria-hidden
    >
      <rect x={1.5} y={1.5} width={21} height={21} rx={3.5} {...frame} />
      {content}
    </svg>
  );
}
