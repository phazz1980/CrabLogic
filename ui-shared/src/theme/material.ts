// Material Design 3 colour scheme from one seed colour.
// Port of crates/crab-editor/src/material.rs: tones are built in OKLCH, the seed gives
// the hue and the chroma, and the chroma is lowered when a colour leaves the sRGB gamut.

/** sRGB colour, each channel 0..255. */
export interface Rgb {
  readonly r: number;
  readonly g: number;
  readonly b: number;
}

/** Chroma of the neutral surfaces and outlines, relative to the seed. */
const NEUTRAL_CHROMA = 0.08;
/** Chroma of the neutral variant (text variant, outlines). */
const NEUTRAL_VARIANT_CHROMA = 0.16;
/** Chroma of the secondary family, relative to the seed. */
const SECONDARY_CHROMA = 0.33;
/** Fixed seed of the error role. */
const ERROR_SEED: Rgb = { r: 179, g: 38, b: 30 };

/** Ready seed colours offered in the settings. */
export const SEEDS: readonly { name: string; color: Rgb }[] = [
  { name: "Синий", color: { r: 0x41, g: 0x69, b: 0xe1 } },
  { name: "Бирюзовый", color: { r: 0x00, g: 0x89, b: 0x7b } },
  { name: "Фиолетовый", color: { r: 0x67, g: 0x50, b: 0xa4 } },
  { name: "Зелёный", color: { r: 0x38, g: 0x8e, b: 0x3c } },
  { name: "Оранжевый", color: { r: 0xe6, g: 0x51, b: 0x00 } },
  { name: "Графит", color: { r: 0x54, g: 0x6e, b: 0x7a } },
];

/** Colour roles of one mode (light or dark), as in Material Design 3. */
export interface Scheme {
  primary: Rgb;
  onPrimary: Rgb;
  primaryContainer: Rgb;
  onPrimaryContainer: Rgb;
  secondary: Rgb;
  onSecondary: Rgb;
  secondaryContainer: Rgb;
  onSecondaryContainer: Rgb;
  surface: Rgb;
  surfaceDim: Rgb;
  surfaceContainerLowest: Rgb;
  surfaceContainerLow: Rgb;
  surfaceContainer: Rgb;
  surfaceContainerHigh: Rgb;
  surfaceContainerHighest: Rgb;
  onSurface: Rgb;
  onSurfaceVariant: Rgb;
  outline: Rgb;
  outlineVariant: Rgb;
  error: Rgb;
  onError: Rgb;
  errorContainer: Rgb;
  onErrorContainer: Rgb;
}

/** OKLab colour: lightness and the two opponent axes. */
interface Lab {
  l: number;
  a: number;
  b: number;
}

/** Colour of the seed's hue and chroma at lightness `toneValue` (0..100). */
export function tone(seed: Rgb, toneValue: number): Rgb {
  return atTone(seed, toneValue, 1.0);
}

/** Near-neutral colour with the seed's hue. */
export function neutral(seed: Rgb, toneValue: number): Rgb {
  return atTone(seed, toneValue, NEUTRAL_CHROMA);
}

/** Neutral colour with a little more chroma, for variant text and outlines. */
export function neutralVariant(seed: Rgb, toneValue: number): Rgb {
  return atTone(seed, toneValue, NEUTRAL_VARIANT_CHROMA);
}

function draculaAccents(seed: Rgb): { primary: Rgb; secondary: Rgb } {
  const hex = toHex(seed).toLowerCase();
  if (hex === "#4169e1" || hex === "#6750a4") {
    return { primary: fromHex("#bd93f9"), secondary: fromHex("#8be9fd") };
  }
  if (hex === "#00897b") {
    return { primary: fromHex("#8be9fd"), secondary: fromHex("#bd93f9") };
  }
  if (hex === "#388e3c") {
    return { primary: fromHex("#50fa7b"), secondary: fromHex("#8be9fd") };
  }
  if (hex === "#e65100") {
    return { primary: fromHex("#ffb86c"), secondary: fromHex("#ff79c6") };
  }
  if (hex === "#546e7a") {
    return { primary: fromHex("#ff79c6"), secondary: fromHex("#bd93f9") };
  }
  return {
    primary: tone(seed, 78),
    secondary: atTone(seed, 78, SECONDARY_CHROMA),
  };
}

/** Colour roles of the seed for the light (`dark == false`) or the dark (Antigravity Dracula) mode. */
export function scheme(seed: Rgb, dark: boolean): Scheme {
  const p = (t: number) => tone(seed, t);
  const s = (t: number) => atTone(seed, t, SECONDARY_CHROMA);
  const n = (t: number) => neutral(seed, t);
  const nv = (t: number) => neutralVariant(seed, t);
  const e = (t: number) => tone(ERROR_SEED, t);
  if (dark) {
    const { primary, secondary } = draculaAccents(seed);
    const onAccent = fromHex("#191a21");
    const fg = fromHex("#f8f8f2");
    return {
      primary,
      onPrimary: onAccent,
      primaryContainer: fromHex("#44475a"),
      onPrimaryContainer: fg,
      secondary,
      onSecondary: onAccent,
      secondaryContainer: fromHex("#3b3e52"),
      onSecondaryContainer: fg,
      surface: fromHex("#21222c"),
      surfaceDim: fromHex("#191a21"),
      surfaceContainerLowest: fromHex("#1e1f29"),
      surfaceContainerLow: fromHex("#242632"),
      surfaceContainer: fromHex("#282a36"),
      surfaceContainerHigh: fromHex("#343746"),
      surfaceContainerHighest: fromHex("#3c3f52"),
      onSurface: fg,
      onSurfaceVariant: fromHex("#9aa8d6"),
      outline: fromHex("#6272a4"),
      outlineVariant: fromHex("#44475a"),
      error: fromHex("#ff5555"),
      onError: onAccent,
      errorContainer: fromHex("#4c242b"),
      onErrorContainer: fromHex("#ffcccc"),
    };
  }
  return {
    primary: p(40),
    onPrimary: p(100),
    primaryContainer: p(90),
    onPrimaryContainer: p(10),
    secondary: s(40),
    onSecondary: s(100),
    secondaryContainer: s(90),
    onSecondaryContainer: s(10),
    surface: n(98),
    surfaceDim: n(87),
    surfaceContainerLowest: n(100),
    surfaceContainerLow: n(96),
    surfaceContainer: n(94),
    surfaceContainerHigh: n(92),
    surfaceContainerHighest: n(90),
    onSurface: n(10),
    onSurfaceVariant: nv(30),
    outline: nv(50),
    outlineVariant: nv(80),
    error: e(40),
    onError: e(100),
    errorContainer: e(90),
    onErrorContainer: e(10),
  };
}

/** WCAG contrast ratio of two colours, from 1 to 21. */
export function contrast(a: Rgb, b: Rgb): number {
  const la = luminance(a);
  const lb = luminance(b);
  const hi = Math.max(la, lb);
  const lo = Math.min(la, lb);
  return (hi + 0.05) / (lo + 0.05);
}

/** Converts a colour to a CSS hex string, e.g. `#4169e1`. */
export function toHex(c: Rgb): string {
  const part = (v: number) => v.toString(16).padStart(2, "0");
  return `#${part(c.r)}${part(c.g)}${part(c.b)}`;
}

/** Parses `#rrggbb` into an Rgb colour. */
export function fromHex(hex: string): Rgb {
  const v = parseInt(hex.slice(1), 16);
  return { r: (v >> 16) & 0xff, g: (v >> 8) & 0xff, b: v & 0xff };
}

function luminance(c: Rgb): number {
  return 0.2126 * srgbToLinear(c.r) + 0.7152 * srgbToLinear(c.g) + 0.0722 * srgbToLinear(c.b);
}

function srgbToLinear(channel: number): number {
  const c = channel / 255;
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

function linearToSrgb(c: number): number {
  const v = Math.min(Math.max(c, 0), 1);
  const s = v <= 0.0031308 ? 12.92 * v : 1.055 * Math.pow(v, 1 / 2.4) - 0.055;
  return Math.min(Math.max(Math.round(s * 255), 0), 255);
}

function toLab(c: Rgb): Lab {
  const r = srgbToLinear(c.r);
  const g = srgbToLinear(c.g);
  const b = srgbToLinear(c.b);
  // Matrices of the OKLab definition by Bjorn Ottosson (public domain).
  const l = Math.cbrt(0.4122215 * r + 0.5363325 * g + 0.0514459 * b);
  const m = Math.cbrt(0.2119035 * r + 0.6806995 * g + 0.107397 * b);
  const s = Math.cbrt(0.0883024 * r + 0.2817188 * g + 0.6299787 * b);
  return {
    l: 0.2104542 * l + 0.793618 * m - 0.004072 * s,
    a: 1.977998 * l - 2.4285922 * m + 0.4505937 * s,
    b: 0.0259040 * l + 0.7827718 * m - 0.808675 * s,
  };
}

/** Linear sRGB channels of a Lab colour; they may lie outside 0..1. */
function labToLinear(lab: Lab): [number, number, number] {
  const l_ = lab.l + 0.3963378 * lab.a + 0.2158038 * lab.b;
  const m_ = lab.l - 0.1055613 * lab.a - 0.0638542 * lab.b;
  const s_ = lab.l - 0.0894842 * lab.a - 1.291486 * lab.b;
  const l = l_ * l_ * l_;
  const m = m_ * m_ * m_;
  const s = s_ * s_ * s_;
  return [
    4.0767417 * l - 3.3077116 * m + 0.2309699 * s,
    -1.268438 * l + 2.6097574 * m - 0.3413194 * s,
    -0.0041961 * l - 0.7034186 * m + 1.7076147 * s,
  ];
}

function inGamut(linear: [number, number, number]): boolean {
  return linear.every((c) => c >= 0 && c <= 1);
}

function fromLab(lab: Lab): Rgb {
  const [r, g, b] = labToLinear(lab);
  return { r: linearToSrgb(r), g: linearToSrgb(g), b: linearToSrgb(b) };
}

/**
 * Seed hue with `chromaFactor` times the seed chroma at lightness `toneValue`.
 * Chroma is lowered by bisection until the colour fits into sRGB.
 */
function atTone(seed: Rgb, toneValue: number, chromaFactor: number): Rgb {
  const base = toLab(seed);
  const chroma = Math.hypot(base.a, base.b) * chromaFactor;
  const hue = Math.atan2(base.b, base.a);
  const l = Math.min(Math.max(toneValue / 100, 0), 1);
  const make = (c: number): Lab => ({ l, a: c * Math.cos(hue), b: c * Math.sin(hue) });
  if (inGamut(labToLinear(make(chroma)))) {
    return fromLab(make(chroma));
  }
  let lo = 0;
  let hi = chroma;
  for (let i = 0; i < 24; i++) {
    const mid = 0.5 * (lo + hi);
    if (inGamut(labToLinear(make(mid)))) {
      lo = mid;
    } else {
      hi = mid;
    }
  }
  return fromLab(make(lo));
}
