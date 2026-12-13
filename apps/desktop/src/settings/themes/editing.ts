/**
 * What the theme editor does to a theme, without the window: copies, new IDs, colors,
 * appearances, the file's text, and the README and changelog of a submission.
 */

import {
  APPEARANCES,
  type Appearance,
  BUILTIN_THEMES,
  type ColorRole,
  DEFAULT_THEME,
  readTheme,
  THEME_FORMAT,
  THEME_ID,
  THEME_SCHEMA_URL,
  type ThemeFile,
  type ThemeProblem,
  themeAppearances,
  validateTheme,
} from "@spellbar/ui";
import type { ThemeFileState } from "../types";

/** Where a theme in the gallery comes from. */
export type ThemeKind = "builtin" | "user" | "installed";

/** A theme the gallery shows. */
export interface GalleryTheme {
  theme: ThemeFile;
  kind: ThemeKind;
  /** The file, for user and installed themes. */
  path: string | null;
}

/** A theme file that cannot be used, with why. */
export interface BrokenTheme {
  id: string;
  path: string;
  problems: string[];
}

/**
 * Every theme by ID, as windows resolve them: the user's file first, then an installed one,
 * then the one built in. Files that cannot be used are listed apart.
 */
export function galleryThemes(files: readonly ThemeFileState[]): {
  themes: GalleryTheme[];
  broken: BrokenTheme[];
} {
  const byId = new Map<string, GalleryTheme>();
  const broken: BrokenTheme[] = [];
  for (const file of files) {
    const theme = file.problems.length === 0 ? readTheme(file.text).theme : null;
    if (!theme) {
      broken.push({ id: file.id, path: file.path, problems: file.problems });
      continue;
    }
    if (!byId.has(theme.id)) byId.set(theme.id, { theme, kind: file.origin, path: file.path });
  }
  const builtins = BUILTIN_THEMES.filter((theme) => !byId.has(theme.id)).map(
    (theme): GalleryTheme => ({ theme, kind: "builtin", path: null }),
  );
  const own = [...byId.values()].sort((a, b) => a.theme.name.localeCompare(b.theme.name));
  return { themes: [...builtins, ...own], broken };
}

/** `"Ember Copy"` → `"ember-copy"`. */
export function slug(name: string): string {
  return (
    name
      .toLowerCase()
      .normalize("NFKD")
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 40) || "theme"
  );
}

/** An ID for a theme of the user's that no theme in `taken` has. */
export function freeId(name: string, taken: ReadonlySet<string>): string {
  const base = `me.${slug(name)}`;
  if (!taken.has(base)) return base;
  for (let index = 2; ; index++) {
    const candidate = `${base}-${index}`;
    if (!taken.has(candidate)) return candidate;
  }
}

/** A copy of `theme` for the user to change: a new name and ID, version 1.0.0. */
export function duplicateTheme(
  theme: ThemeFile,
  taken: ReadonlySet<string>,
  author = "Me",
): ThemeFile {
  const name = `${theme.name} Copy`.slice(0, 40);
  const copy = structuredClone(theme);
  delete copy.homepage;
  // A copy of the high-contrast theme is the user's own: it may no longer meet the bar.
  delete copy.highContrast;
  return {
    ...copy,
    $schema: THEME_SCHEMA_URL,
    format: THEME_FORMAT,
    id: freeId(name, taken),
    name,
    version: "1.0.0",
    author,
  };
}

/** Sets a color of one appearance; an empty value leaves the role to be derived. */
export function setColor(
  theme: ThemeFile,
  appearance: Appearance,
  role: ColorRole,
  value: string,
): ThemeFile {
  const palette = { ...(theme.colors[appearance] ?? {}) };
  if (value.trim()) palette[role] = value.trim();
  else delete palette[role];
  return { ...theme, colors: { ...theme.colors, [appearance]: palette } };
}

/**
 * Turns an appearance on or off. A new appearance starts from the default theme's palette for
 * it; the last appearance cannot be turned off.
 */
export function setAppearance(theme: ThemeFile, appearance: Appearance, on: boolean): ThemeFile {
  const colors = { ...theme.colors };
  if (on) {
    if (colors[appearance]) return theme;
    colors[appearance] = { ...(DEFAULT_THEME.colors[appearance] ?? {}) };
  } else {
    if (themeAppearances(theme).length <= 1) return theme;
    delete colors[appearance];
  }
  return { ...theme, colors };
}

const KEY_ORDER = [
  "$schema",
  "format",
  "id",
  "name",
  "version",
  "author",
  "description",
  "license",
  "homepage",
  "highContrast",
  "colors",
  "radius",
  "font",
  "vibrancy",
  "density",
];

/** The theme file's text: keys in the documented order, two spaces, a final newline. */
export function themeText(theme: ThemeFile): string {
  const ordered: Record<string, unknown> = {};
  const source = theme as unknown as Record<string, unknown>;
  for (const key of KEY_ORDER) if (source[key] !== undefined) ordered[key] = source[key];
  for (const key of Object.keys(source))
    if (!(key in ordered) && source[key] !== undefined) ordered[key] = source[key];
  if (theme.colors) {
    const colors: Record<string, unknown> = {};
    for (const appearance of APPEARANCES)
      if (theme.colors[appearance]) colors[appearance] = theme.colors[appearance];
    ordered.colors = colors;
  }
  return `${JSON.stringify(ordered, null, 2)}\n`;
}

/** The editor's problems with a theme: errors stop saving, warnings do not. */
export function problemsOf(theme: ThemeFile): ThemeProblem[] {
  return validateTheme(JSON.parse(themeText(theme))).problems;
}

/** Whether `id` can be a theme's ID. */
export function isThemeId(id: string): boolean {
  return THEME_ID.test(id);
}

/** The README a submission starts with. */
export function readmeFor(theme: ThemeFile): string {
  const appearances = themeAppearances(theme)
    .map((appearance) => (appearance === "light" ? "light" : "dark"))
    .join(" and ");
  const lines = [
    `# ${theme.name}`,
    "",
    theme.description ?? `A ${appearances} theme for Spellbar.`,
    "",
    "## What it looks like",
    "",
    `- Appearances: ${appearances}`,
    `- Corners: ${theme.radius?.panel ?? 14} px panels, ${theme.radius?.control ?? 8} px controls`,
    `- Text: ${theme.font?.size ?? 14} px${theme.font?.family ? `, ${theme.font.family}` : ""}`,
    `- Density: ${theme.density ?? "comfortable"}`,
  ];
  if (theme.highContrast) lines.push("- Made for people who need more contrast (WCAG AAA)");
  lines.push(
    "",
    "## Using it",
    "",
    "Install it from Settings › Store › Themes, then pick it in Settings › Appearance.",
    "",
  );
  return lines.join("\n");
}

/** The changelog a submission starts with. */
export function changelogFor(theme: ThemeFile, date = new Date()): string {
  const day = date.toISOString().slice(0, 10);
  return `# Changelog\n\n## ${theme.version} (${day})\n\n- First version.\n`;
}
