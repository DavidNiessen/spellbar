/**
 * A palette with every role filled in: what a theme sets, and what follows from it for the
 * roles it leaves out. Translucent colors are kept as they are for painting; contrast is
 * measured on the colors as they show, painted over the panel, which is painted over black
 * (dark) or white (light) where the system draws no material behind it.
 */

import {
  BLACK,
  composite,
  contrastRatio,
  mix,
  parseColor,
  type Rgba,
  readableOn,
  WHITE,
  withAlpha,
} from "./color";
import type { Appearance, ColorRole, ThemePalette } from "./format";

/** Every role, parsed. */
export type ResolvedPalette = Record<ColorRole, Rgba>;

/** The semantic colors of the default theme, for palettes that leave them out. */
const SEMANTIC: Record<Appearance, Record<"success" | "warning" | "danger", string>> = {
  light: { success: "#15803d", warning: "#b45309", danger: "#dc2626" },
  dark: { success: "#4ade80", warning: "#fbbf24", danger: "#f87171" },
};

/**
 * `from` faded toward `to` by `amount`, or by less where that would bring it under WCAG AA
 * (4.5:1) on one of `grounds`: derived tertiary text and placeholders stay readable (SET-9).
 * Stays at `from` when even that does not reach 4.5:1.
 */
export function fadeReadable(from: Rgba, to: Rgba, amount: number, grounds: Rgba[]): Rgba {
  for (let step = Math.round(amount * 50); step > 0; step--) {
    const color = mix(from, to, step / 50);
    if (grounds.every((ground) => contrastRatio(color, ground) >= 4.5)) return color;
  }
  return from;
}

/** The backdrop the panel is measured on. */
export function backdrop(appearance: Appearance): Rgba {
  return appearance === "dark" ? BLACK : WHITE;
}

/**
 * Fills in the roles a palette leaves out, from its panel, text and accent. `null` when a
 * required role is missing or a color cannot be read (validation names which).
 */
export function resolvePalette(
  palette: ThemePalette,
  appearance: Appearance,
): ResolvedPalette | null {
  const read = (role: ColorRole) => {
    const text = palette[role];
    return text === undefined ? undefined : parseColor(text);
  };
  const panel = read("panel");
  const text = read("text");
  const secondary = read("textSecondary");
  const accent = read("accent");
  if (!panel || !text || !secondary || !accent) return null;
  const dark = appearance === "dark";
  const tint = (alpha: number) => withAlpha(text, alpha);
  const solidPanel = composite(panel, backdrop(appearance));
  const or = (role: ColorRole, fallback: () => Rgba) => {
    const value = read(role);
    return value === null ? null : (value ?? fallback());
  };
  const selection = or("selection", () => tint(dark ? 0.1 : 0.075));
  const secondaryShown = composite(secondary, solidPanel);
  const textGrounds = selection ? [solidPanel, composite(selection, solidPanel)] : [solidPanel];
  const parts = {
    panel,
    surface: or("surface", () => tint(dark ? 0.04 : 0.03)),
    surfaceRaised: or("surfaceRaised", () =>
      withAlpha(mix(solidPanel, composite(text, solidPanel), dark ? 0.08 : 0.02), 0.98),
    ),
    border: or("border", () => tint(0.1)),
    separator: or("separator", () => tint(0.08)),
    hover: or("hover", () => tint(dark ? 0.05 : 0.04)),
    selection,
    text,
    textSecondary: secondary,
    textTertiary: or("textTertiary", () =>
      fadeReadable(secondaryShown, solidPanel, 0.22, textGrounds),
    ),
    placeholder: or("placeholder", () =>
      fadeReadable(secondaryShown, solidPanel, 0.3, [solidPanel]),
    ),
    accent,
    accentContrast: or("accentContrast", () => readableOn(composite(accent, solidPanel))),
    success: or("success", () => parseColor(SEMANTIC[appearance].success) as Rgba),
    warning: or("warning", () => parseColor(SEMANTIC[appearance].warning) as Rgba),
    danger: or("danger", () => parseColor(SEMANTIC[appearance].danger) as Rgba),
  };
  for (const value of Object.values(parts)) if (value === null) return null;
  return parts as ResolvedPalette;
}

/** Where a role is painted, for contrast: the panel, a raised surface or the selection. */
export type Ground = "panel" | "surfaceRaised" | "selection" | "accent";

/** A role's color as it shows on `ground`, opaque. */
export function shown(palette: ResolvedPalette, appearance: Appearance, ground: Ground): Rgba {
  const panel = composite(palette.panel, backdrop(appearance));
  if (ground === "panel") return panel;
  return composite(palette[ground], panel);
}

/** The contrast of `role` painted on `ground`. */
export function contrastOf(
  palette: ResolvedPalette,
  appearance: Appearance,
  role: ColorRole,
  ground: Ground,
): number {
  const background = shown(palette, appearance, ground);
  return contrastRatio(composite(palette[role], background), background);
}
