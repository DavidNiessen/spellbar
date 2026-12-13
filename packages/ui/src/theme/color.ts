/**
 * Colors as themes write them, and the WCAG 2.2 contrast between them.
 *
 * Themes take hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`) and `rgb()`/`rgba()` in both the
 * comma and the space syntax (`rgb(30 30 34 / 0.97)`), the forms the design tokens use. The
 * same rules are in `schemas/theme.v1.json` and in the app's Rust reader.
 */

/** A color with straight (not premultiplied) alpha: channels 0–255, alpha 0–1. */
export interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

const HEX = /^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const FUNCTION = /^rgba?\(\s*([^)]*)\)$/i;
const NUMBER = /^(?:\d+(?:\.\d*)?|\.\d+)(%?)$/;

function channel(text: string, alpha: boolean): number | null {
  const match = NUMBER.exec(text);
  if (!match) return null;
  const value = Number.parseFloat(text);
  if (alpha) {
    const a = match[1] ? value / 100 : value;
    return a >= 0 && a <= 1 ? a : null;
  }
  const c = match[1] ? (value / 100) * 255 : value;
  return c >= 0 && c <= 255 ? c : null;
}

/** Parses a theme color; `null` when it is not one of the accepted forms. */
export function parseColor(text: string): Rgba | null {
  const value = text.trim();
  if (HEX.test(value)) {
    let digits = value.slice(1);
    if (digits.length <= 4) digits = [...digits].map((digit) => digit + digit).join("");
    const byte = (index: number) => Number.parseInt(digits.slice(index, index + 2), 16);
    return {
      r: byte(0),
      g: byte(2),
      b: byte(4),
      a: digits.length === 8 ? byte(6) / 255 : 1,
    };
  }
  const match = FUNCTION.exec(value);
  if (!match?.[1]) return null;
  const body = match[1].trim();
  let parts: string[];
  let alphaText: string | undefined;
  if (body.includes(",")) {
    parts = body.split(",").map((part) => part.trim());
    if (parts.length === 4) alphaText = parts.pop();
  } else {
    const [colors, alpha, ...rest] = body.split("/");
    if (rest.length || colors === undefined) return null;
    parts = colors.trim().split(/\s+/);
    alphaText = alpha?.trim();
  }
  if (parts.length !== 3) return null;
  const [r, g, b] = parts.map((part) => channel(part, false));
  const a = alphaText === undefined ? 1 : channel(alphaText, true);
  if (r == null || g == null || b == null || a == null) return null;
  return { r, g, b, a };
}

const hex2 = (value: number) =>
  Math.round(Math.min(255, Math.max(0, value)))
    .toString(16)
    .padStart(2, "0");

/** `#rrggbb`, or `#rrggbbaa` when not opaque. */
export function toHex(color: Rgba): string {
  const alpha = color.a >= 1 ? "" : hex2(color.a * 255);
  return `#${hex2(color.r)}${hex2(color.g)}${hex2(color.b)}${alpha}`;
}

/** CSS for a color: hex when opaque, `rgb(r g b / a)` otherwise. */
export function toCss(color: Rgba): string {
  if (color.a >= 1) return toHex(color);
  const round = (value: number) => Math.round(value);
  return `rgb(${round(color.r)} ${round(color.g)} ${round(color.b)} / ${Number(color.a.toFixed(3))})`;
}

/** The same color with another alpha. */
export function withAlpha(color: Rgba, a: number): Rgba {
  return { ...color, a };
}

/** `top` painted over `bottom` (source-over). */
export function composite(top: Rgba, bottom: Rgba): Rgba {
  const a = top.a + bottom.a * (1 - top.a);
  if (a === 0) return { r: 0, g: 0, b: 0, a: 0 };
  const mix = (t: number, b: number) => (t * top.a + b * bottom.a * (1 - top.a)) / a;
  return { r: mix(top.r, bottom.r), g: mix(top.g, bottom.g), b: mix(top.b, bottom.b), a };
}

/** `from` moved `amount` (0–1) of the way to `to`, opaque results for opaque inputs. */
export function mix(from: Rgba, to: Rgba, amount: number): Rgba {
  const step = (a: number, b: number) => a + (b - a) * amount;
  return {
    r: step(from.r, to.r),
    g: step(from.g, to.g),
    b: step(from.b, to.b),
    a: step(from.a, to.a),
  };
}

/** WCAG relative luminance of an opaque color. */
export function luminance(color: Rgba): number {
  const linear = (value: number) => {
    const c = value / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);
}

/** The WCAG contrast ratio (1–21) of two opaque colors. */
export function contrastRatio(a: Rgba, b: Rgba): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

export const WHITE: Rgba = { r: 255, g: 255, b: 255, a: 1 };
export const BLACK: Rgba = { r: 0, g: 0, b: 0, a: 1 };

/** Black or white, whichever reads better on `background`. */
export function readableOn(background: Rgba): Rgba {
  return contrastRatio(WHITE, background) >= contrastRatio(BLACK, background) ? WHITE : BLACK;
}
