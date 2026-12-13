/**
 * The theme file (EXT-10): a JSON document that sets Spellbar's design tokens. JSON Schema:
 * `schemas/theme.v1.json`; the rules are checked by `validateTheme` here, by the app's Rust
 * reader before a theme is installed, and by `spellbar-plugin marketplace check`.
 *
 * A theme sets color roles, never individual components (docs/spec/design.md, section 3),
 * for a light and a dark appearance or for one of them, plus a few bounded knobs: corner
 * radii, the font, how translucent the panel is and how dense the bar's rows are.
 */

/** Version of the theme format. */
export const THEME_FORMAT = 1;

/** The theme every window starts with. */
export const DEFAULT_THEME_ID = "spellbar.default";
/** The theme used instead of the default one when the system asks for more contrast. */
export const HIGH_CONTRAST_THEME_ID = "spellbar.high-contrast";

/** Light or dark. */
export type Appearance = "light" | "dark";
export const APPEARANCES: readonly Appearance[] = ["light", "dark"];

/** How much room the bar's rows take. */
export type Density = "comfortable" | "compact";

/** The color roles a palette sets, in the order the editor shows them. */
export const COLOR_ROLES = [
  "panel",
  "surface",
  "surfaceRaised",
  "border",
  "separator",
  "hover",
  "selection",
  "text",
  "textSecondary",
  "textTertiary",
  "placeholder",
  "accent",
  "accentContrast",
  "success",
  "warning",
  "danger",
] as const;
export type ColorRole = (typeof COLOR_ROLES)[number];

/** Roles every palette must set; the others are derived from them when left out. */
export const REQUIRED_ROLES: readonly ColorRole[] = ["panel", "text", "textSecondary", "accent"];

/** What each role colors, for the editor and the schema. */
export const ROLE_INFO: Record<ColorRole, { label: string; description: string }> = {
  panel: { label: "Panel", description: "The background of the bar, settings and widgets." },
  surface: { label: "Surface", description: "Fields, cards and grouped rows on the panel." },
  surfaceRaised: { label: "Raised Surface", description: "Menus, dialogs and popovers." },
  border: { label: "Border", description: "The panel's edge and control borders." },
  separator: { label: "Separator", description: "Lines between sections." },
  hover: { label: "Hover", description: "A row under the pointer." },
  selection: { label: "Selection", description: "The selected row." },
  text: { label: "Text", description: "Titles and everything you read first." },
  textSecondary: { label: "Secondary Text", description: "Subtitles, labels and accessories." },
  textTertiary: { label: "Tertiary Text", description: "Hints and section headers." },
  placeholder: { label: "Placeholder", description: "Empty fields' prompts." },
  accent: { label: "Accent", description: "Primary buttons, focus rings and links." },
  accentContrast: {
    label: "Text on Accent",
    description: "Text and icons on accent-colored buttons.",
  },
  success: { label: "Success", description: "Confirmations and positive values." },
  warning: { label: "Warning", description: "Things to look at." },
  danger: { label: "Danger", description: "Errors and destructive actions." },
};

/** One appearance's colors. */
export type ThemePalette = Partial<Record<ColorRole, string>>;

/** Bounds of the numeric settings. */
export const LIMITS = {
  panelRadius: { min: 0, max: 24 },
  controlRadius: { min: 0, max: 16 },
  fontSize: { min: 12, max: 16 },
  fontFamilyLength: 120,
  vibrancy: { min: 0, max: 1 },
  nameLength: 40,
  descriptionLength: 240,
} as const;

/** A theme file. */
export interface ThemeFile {
  $schema?: string;
  /** [`THEME_FORMAT`]. */
  format: 1;
  /** Reverse-DNS, like plugin IDs: `acme.midnight`. */
  id: string;
  name: string;
  /** SemVer. */
  version: string;
  author: string;
  description?: string;
  /** An SPDX licence expression. */
  license?: string;
  homepage?: string;
  /** Meant for people who need more contrast: the stricter checks apply (SET-9). */
  highContrast?: boolean;
  /** At least one appearance. */
  colors: Partial<Record<Appearance, ThemePalette>>;
  /** Corner radii in pixels. */
  radius?: { panel?: number; control?: number };
  /** A font family (fallbacks are added) and the base text size in pixels. */
  font?: { family?: string; size?: number };
  /** How much of the desktop shows through the panel where the system blurs it, 0–1. */
  vibrancy?: number;
  density?: Density;
}

/** The URL themes name as `$schema`. */
export const THEME_SCHEMA_URL = "https://davidniessen.github.io/spellbar/schemas/theme.v1.json";

/** The appearances a theme has, light first. */
export function themeAppearances(theme: ThemeFile): Appearance[] {
  return APPEARANCES.filter((appearance) => theme.colors[appearance] !== undefined);
}

/** The appearance a theme shows for the one asked for: the other when it has only one. */
export function appearanceFor(theme: ThemeFile, wanted: Appearance): Appearance {
  if (theme.colors[wanted]) return wanted;
  return wanted === "light" ? "dark" : "light";
}

/** The colors a theme's card shows: panel, text, accent and selection per appearance. */
export function themeSwatches(theme: ThemeFile): string[][] {
  return themeAppearances(theme).map((appearance) => {
    const palette = theme.colors[appearance] ?? {};
    return [
      palette.panel ?? "",
      palette.text ?? "",
      palette.accent ?? "",
      palette.selection ?? palette.text ?? "",
    ];
  });
}
