/**
 * A theme as CSS custom properties: the design tokens of `tokens.css` that themes set. The
 * app writes them on the document element; canvas widgets get the same set through their
 * bridge.
 */

import { composite, type Rgba, toCss, withAlpha } from "./color";
import type { Appearance, ThemeFile } from "./format";
import { appearanceFor } from "./format";
import { backdrop, type ResolvedPalette, resolvePalette } from "./palette";

/** The system font stack themes' fonts fall back to (the same as tokens.css). */
export const SYSTEM_FONTS =
  'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI Variable Text", "Segoe UI", Inter, Cantarell, "Noto Sans", sans-serif';

/** Layout of the bar by density, in pixels. */
const DENSITY = {
  comfortable: { search: 56, row: 44, section: 28, footer: 40 },
  compact: { search: 48, row: 36, section: 24, footer: 34 },
} as const;

/** The properties a theme sets, by name with the leading `--g-`. */
export type ThemeTokens = Record<string, string>;

function mixToward(from: Rgba, to: Rgba, amount: number): Rgba {
  return {
    r: from.r + (to.r - from.r) * amount,
    g: from.g + (to.g - from.g) * amount,
    b: from.b + (to.b - from.b) * amount,
    a: 1,
  };
}

/** The color tokens of a resolved palette. */
export function colorTokens(
  palette: ResolvedPalette,
  appearance: Appearance,
  vibrancy: number,
): ThemeTokens {
  const dark = appearance === "dark";
  const solidPanel = composite(palette.panel, backdrop(appearance));
  const solidText = composite(palette.text, solidPanel);
  const translucent = withAlpha(palette.panel, Math.min(palette.panel.a, 1 - 0.38 * vibrancy));
  return {
    panel: toCss(palette.panel),
    "panel-translucent": toCss(translucent),
    "panel-border": toCss(palette.border),
    surface: toCss(palette.surface),
    "surface-raised": toCss(palette.surfaceRaised),
    "row-hover": toCss(palette.hover),
    "row-selected": toCss(palette.selection),
    separator: toCss(palette.separator),
    "text-primary": toCss(palette.text),
    "text-secondary": toCss(palette.textSecondary),
    "text-tertiary": toCss(palette.textTertiary),
    "text-placeholder": toCss(palette.placeholder),
    accent: toCss(palette.accent),
    "accent-strong": toCss(mixToward(palette.accent, solidText, 0.15)),
    "accent-contrast": toCss(palette.accentContrast),
    "accent-soft": toCss(withAlpha(palette.accent, dark ? 0.18 : 0.12)),
    success: toCss(palette.success),
    warning: toCss(palette.warning),
    danger: toCss(palette.danger),
    "kbd-bg": toCss(withAlpha(palette.text, dark ? 0.08 : 0.05)),
    "kbd-border": toCss(palette.border),
    "shadow-popover": `0 12px 32px rgb(0 0 0 / ${dark ? 0.45 : 0.16}), 0 0 0 1px ${toCss(palette.separator)}`,
    "tile-shadow": `inset 0 0 0 1px ${toCss(withAlpha(palette.border, palette.border.a * 0.8))}`,
  };
}

/** Every token a theme sets for an appearance; `null` when its palette cannot be read. */
export function themeTokens(theme: ThemeFile, wanted: Appearance): ThemeTokens | null {
  const appearance = appearanceFor(theme, wanted);
  const palette = theme.colors[appearance];
  const resolved = palette && resolvePalette(palette, appearance);
  if (!resolved) return null;
  const size = theme.font?.size ?? 14;
  const panelRadius = theme.radius?.panel ?? 14;
  const controlRadius = theme.radius?.control ?? 8;
  const density = DENSITY[theme.density ?? "comfortable"];
  const px = (value: number) => `${value}px`;
  return {
    ...colorTokens(resolved, appearance, theme.vibrancy ?? 1),
    "font-sans": theme.font?.family ? `${theme.font.family}, ${SYSTEM_FONTS}` : SYSTEM_FONTS,
    "text-xs": px(size - 2),
    "text-sm": px(size - 1),
    "text-md": px(size),
    "text-lg": px(size + 2),
    "text-xl": px(size + 6),
    "text-2xl": px(size + 14),
    "radius-sm": px(Math.max(0, controlRadius - 2)),
    "radius-md": px(controlRadius),
    "radius-lg": px(panelRadius),
    "bar-search-height": px(density.search),
    "bar-row-height": px(density.row),
    "bar-section-height": px(density.section),
    "bar-footer-height": px(density.footer),
  };
}

/** The tokens as a CSS declaration block body: `--g-panel: …; …`. */
export function tokensCss(tokens: ThemeTokens): string {
  return Object.entries(tokens)
    .map(([name, value]) => `--g-${name}: ${value};`)
    .join(" ");
}
