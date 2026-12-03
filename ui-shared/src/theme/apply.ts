// Writes the Material roles as CSS variables and maps the shadcn variables onto them.
// The choice (light/dark and the seed) is remembered in localStorage when the browser allows it.

import { scheme, SEEDS, toHex, type Rgb, type Scheme } from "./material";

export interface ThemeChoice {
  dark: boolean;
  /** Index into SEEDS. */
  seed: number;
}

const STORAGE_KEY = "crablogic.theme";
const DEFAULT_CHOICE: ThemeChoice = { dark: false, seed: 0 };

/** Reads the saved choice; any failure (no storage, bad JSON) gives the default. */
export function loadThemeChoice(): ThemeChoice {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_CHOICE;
    const parsed = JSON.parse(raw) as Partial<ThemeChoice>;
    const seed =
      typeof parsed.seed === "number" && parsed.seed >= 0 && parsed.seed < SEEDS.length
        ? parsed.seed
        : DEFAULT_CHOICE.seed;
    return { dark: parsed.dark === true, seed };
  } catch {
    return DEFAULT_CHOICE;
  }
}

/** Saves the choice; if storage is unavailable the theme simply is not remembered. */
export function saveThemeChoice(choice: ThemeChoice): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(choice));
  } catch {
    // Storage can be blocked (private window, disabled site data); the theme still works.
  }
}

/** Signal colours of the logic canvas and the project tree: the same as the editor's theme
 * (theme.rs). Tree rows take the colour of the links of their type (CLAUDE.md). */
const SIGNAL_COLORS = {
  light: { bool: "#000000", int: "#0000ff", float: "#7f3f3f", string: "#8000a0" },
  dark: { bool: "#e1e1e1", int: "#6088ff", float: "#c47878", string: "#c882e6" },
} as const;

/** Role name in the scheme to CSS variable suffix, e.g. onPrimary -> on-primary. */
function kebab(name: string): string {
  return name.replace(/[A-Z]/g, (ch) => `-${ch.toLowerCase()}`);
}

function setVar(root: HTMLElement, name: string, value: string): void {
  root.style.setProperty(name, value);
}

function writeRoles(root: HTMLElement, s: Scheme): void {
  for (const [role, color] of Object.entries(s) as [string, Rgb][]) {
    setVar(root, `--md-${kebab(role)}`, toHex(color));
  }
}

function writeShadcn(root: HTMLElement, s: Scheme): void {
  const map: Record<string, string> = {
    "--background": toHex(s.surface),
    "--foreground": toHex(s.onSurface),
    "--card": toHex(s.surfaceContainer),
    "--card-foreground": toHex(s.onSurface),
    "--popover": toHex(s.surfaceContainerHigh),
    "--popover-foreground": toHex(s.onSurface),
    "--primary": toHex(s.primary),
    "--primary-foreground": toHex(s.onPrimary),
    "--secondary": toHex(s.secondaryContainer),
    "--secondary-foreground": toHex(s.onSecondaryContainer),
    "--muted": toHex(s.surfaceContainerHigh),
    "--muted-foreground": toHex(s.onSurfaceVariant),
    "--accent": toHex(s.primaryContainer),
    "--accent-foreground": toHex(s.onPrimaryContainer),
    "--border": toHex(s.outlineVariant),
    "--input": toHex(s.outline),
    "--ring": toHex(s.primary),
    "--destructive": toHex(s.error),
    "--destructive-foreground": toHex(s.onError),
    "--inverse-surface": toHex(s.onSurface),
    "--inverse-on-surface": toHex(s.surface),
  };
  for (const [name, value] of Object.entries(map)) setVar(root, name, value);
}

/** Applies a seed and a mode to the whole document. */
export function applyTheme(choice: ThemeChoice): void {
  const root = document.documentElement;
  const seed: Rgb = SEEDS[choice.seed]?.color ?? SEEDS[0].color;
  const s = scheme(seed, choice.dark);
  writeRoles(root, s);
  writeShadcn(root, s);
  const signals = choice.dark ? SIGNAL_COLORS.dark : SIGNAL_COLORS.light;
  setVar(root, "--type-bool", signals.bool);
  setVar(root, "--type-int", signals.int);
  setVar(root, "--type-float", signals.float);
  setVar(root, "--type-string", signals.string);
  setVar(root, "--signal-bool", signals.bool);
  setVar(root, "--signal-int", signals.int);
  setVar(root, "--signal-float", signals.float);
  setVar(root, "--signal-string", signals.string);
  setVar(root, "--md-warning", choice.dark ? "#ffb951" : "#b26a00");
  setVar(root, "--panel-paper", choice.dark ? toHex(s.surfaceContainerLow) : "#ffffff");
  setVar(root, "--panel-ink", choice.dark ? toHex(s.onSurface) : "#202020");
  setVar(root, "--panel-weak", choice.dark ? toHex(s.onSurfaceVariant) : "#707070");
  setVar(root, "--panel-earth", choice.dark ? "#5fb86c" : "#2e8b3a");
  setVar(root, "--panel-low", choice.dark ? "#6b9df0" : "#2a5db0");
  root.classList.toggle("dark", choice.dark);
  root.style.colorScheme = choice.dark ? "dark" : "light";
}
