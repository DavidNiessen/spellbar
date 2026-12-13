/**
 * Checks a theme file: its shape, its bounds and the contrast of its colors.
 *
 * Errors keep a theme from being used, saved for the store or installed; warnings are shown
 * in the editor and by `spellbar-plugin marketplace check`. Contrast follows WCAG 2.2: text
 * meets AA (4.5:1) on the panel, raised surfaces and the selection. Tertiary text (section
 * headers, kinds, hints) and placeholders are text too, so they are held to 4.5:1 on the panel
 * and, for tertiary text, on the selection, but only with a warning. Colored accents need 3:1.
 * Themes marked `highContrast` must meet AAA (7:1) for text and 4.5:1 for everything else
 * (SET-9).
 */

import { parseColor } from "./color";
import {
  APPEARANCES,
  type Appearance,
  COLOR_ROLES,
  type ColorRole,
  LIMITS,
  REQUIRED_ROLES,
  ROLE_INFO,
  THEME_FORMAT,
  type ThemeFile,
} from "./format";
import { contrastOf, type Ground, resolvePalette } from "./palette";

/** A problem with a theme, at a JSON path such as `colors.dark.text`. */
export interface ThemeProblem {
  severity: "error" | "warning";
  path: string;
  message: string;
}

/** A pair of colors whose contrast is checked. */
export interface ContrastCheck {
  role: ColorRole;
  ground: Ground;
  /** Below this, a warning. */
  minimum: number;
  /** Below this, an error; `null` when only a warning is given. */
  required: number | null;
  /** What high-contrast themes need, as an error. */
  high: number;
}

/** Every pair the checks look at. The editor shows the same ones. */
export const CONTRAST_CHECKS: readonly ContrastCheck[] = [
  { role: "text", ground: "panel", minimum: 4.5, required: 4.5, high: 7 },
  { role: "text", ground: "surfaceRaised", minimum: 4.5, required: 4.5, high: 7 },
  { role: "text", ground: "selection", minimum: 4.5, required: 4.5, high: 7 },
  { role: "textSecondary", ground: "panel", minimum: 4.5, required: 3, high: 7 },
  { role: "textSecondary", ground: "selection", minimum: 4.5, required: 3, high: 7 },
  { role: "textTertiary", ground: "panel", minimum: 4.5, required: null, high: 4.5 },
  { role: "textTertiary", ground: "selection", minimum: 4.5, required: null, high: 4.5 },
  { role: "placeholder", ground: "panel", minimum: 4.5, required: null, high: 4.5 },
  { role: "accentContrast", ground: "accent", minimum: 4.5, required: 3, high: 7 },
  { role: "accent", ground: "panel", minimum: 3, required: null, high: 4.5 },
  { role: "success", ground: "panel", minimum: 3, required: null, high: 4.5 },
  { role: "warning", ground: "panel", minimum: 3, required: null, high: 4.5 },
  { role: "danger", ground: "panel", minimum: 3, required: null, high: 4.5 },
  { role: "border", ground: "panel", minimum: 1, required: null, high: 3 },
];

const GROUND_LABEL: Record<Ground, string> = {
  panel: "the panel",
  surfaceRaised: "raised surfaces",
  selection: "the selection",
  accent: "the accent",
};

/** How a pair measured, for the editor's indicators. */
export interface ContrastResult extends ContrastCheck {
  appearance: Appearance;
  ratio: number;
  /** "pass", "warning" (below `minimum`) or "error" (below what is required). */
  level: "pass" | "warning" | "error";
  /** The ratio this theme needs to pass without a warning. */
  target: number;
}

/** Measures every pair of one appearance; `[]` when its palette cannot be read. */
export function contrastResults(theme: ThemeFile, appearance: Appearance): ContrastResult[] {
  const palette = theme.colors[appearance];
  if (!palette) return [];
  const resolved = resolvePalette(palette, appearance);
  if (!resolved) return [];
  const high = theme.highContrast === true;
  return CONTRAST_CHECKS.map((check) => {
    const ratio = contrastOf(resolved, appearance, check.role, check.ground);
    const required = high ? check.high : check.required;
    const target = high ? check.high : check.minimum;
    const level =
      required !== null && ratio < required - 0.005
        ? "error"
        : ratio < target - 0.005
          ? "warning"
          : "pass";
    return { ...check, appearance, ratio, level, target };
  });
}

/** "4.52:1". */
export function formatRatio(ratio: number): string {
  return `${(Math.floor(ratio * 100) / 100).toFixed(2)}:1`;
}

export const THEME_ID = /^[a-z0-9]+(-[a-z0-9]+)*(\.[a-z0-9]+(-[a-z0-9]+)*)+$/;
const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;
/** Font family lists without anything CSS could read as more than names. */
const FONT_FAMILY = /^[A-Za-z0-9 ,'"-]+$/;
const TOP_KEYS = new Set([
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
]);

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/**
 * Checks `value` (a parsed theme file). Returns the theme when it has no errors, and every
 * problem found.
 */
export function validateTheme(value: unknown): {
  theme: ThemeFile | null;
  problems: ThemeProblem[];
} {
  const problems: ThemeProblem[] = [];
  const error = (path: string, message: string) =>
    problems.push({ severity: "error", path, message });
  if (!isObject(value)) {
    error("", "a theme is a JSON object");
    return { theme: null, problems };
  }
  for (const key of Object.keys(value)) {
    if (!TOP_KEYS.has(key)) error(key, "is not a theme setting");
  }
  if (value.format !== THEME_FORMAT) error("format", `must be ${THEME_FORMAT}`);
  const text = (key: string, required: boolean, max?: number) => {
    const field = value[key];
    if (field === undefined) {
      if (required) error(key, "is required");
      return;
    }
    if (typeof field !== "string" || field.trim() === "") error(key, "must be text");
    else if (max !== undefined && field.length > max)
      error(key, `must be at most ${max} characters`);
  };
  text("$schema", false);
  text("name", true, LIMITS.nameLength);
  text("author", true, 80);
  text("description", false, LIMITS.descriptionLength);
  text("license", false, 80);
  text("homepage", false);
  if (typeof value.id !== "string") error("id", "is required");
  else if (value.id.length > 64 || !THEME_ID.test(value.id))
    error("id", "must be reverse-DNS like acme.midnight: lowercase words joined by dots");
  if (typeof value.version !== "string") error("version", "is required");
  else if (!SEMVER.test(value.version)) error("version", "must be a version like 1.0.0");
  if (typeof value.homepage === "string" && !value.homepage.startsWith("https://"))
    error("homepage", "must be an https:// URL");
  if (value.highContrast !== undefined && typeof value.highContrast !== "boolean")
    error("highContrast", "must be true or false");

  // Colors.
  if (!isObject(value.colors)) {
    error("colors", "must set a light or a dark palette, or both");
  } else {
    const appearances = Object.keys(value.colors);
    if (appearances.length === 0) error("colors", "must set a light or a dark palette, or both");
    for (const key of appearances) {
      if (!APPEARANCES.includes(key as Appearance)) {
        error(`colors.${key}`, "is not an appearance: use light or dark");
        continue;
      }
      const palette = value.colors[key];
      const at = `colors.${key}`;
      if (!isObject(palette)) {
        error(at, "must be an object of colors");
        continue;
      }
      for (const role of REQUIRED_ROLES) {
        if (palette[role] === undefined) error(`${at}.${role}`, "is required");
      }
      for (const [role, color] of Object.entries(palette)) {
        if (!COLOR_ROLES.includes(role as ColorRole)) {
          error(`${at}.${role}`, "is not a color role");
        } else if (typeof color !== "string" || parseColor(color) === null) {
          error(`${at}.${role}`, "must be a color: #rrggbb, #rrggbbaa or rgb(r g b / a)");
        }
      }
    }
  }

  // Bounds.
  const number = (path: string, field: unknown, min: number, max: number) => {
    if (field === undefined) return;
    if (typeof field !== "number" || !Number.isFinite(field) || field < min || field > max)
      error(path, `must be a number from ${min} to ${max}`);
  };
  if (value.radius !== undefined) {
    if (!isObject(value.radius)) error("radius", "must be an object");
    else {
      for (const key of Object.keys(value.radius))
        if (key !== "panel" && key !== "control") error(`radius.${key}`, "is not a radius");
      number("radius.panel", value.radius.panel, LIMITS.panelRadius.min, LIMITS.panelRadius.max);
      number(
        "radius.control",
        value.radius.control,
        LIMITS.controlRadius.min,
        LIMITS.controlRadius.max,
      );
    }
  }
  if (value.font !== undefined) {
    if (!isObject(value.font)) error("font", "must be an object");
    else {
      for (const key of Object.keys(value.font))
        if (key !== "family" && key !== "size") error(`font.${key}`, "is not a font setting");
      number("font.size", value.font.size, LIMITS.fontSize.min, LIMITS.fontSize.max);
      const family = value.font.family;
      if (family !== undefined) {
        if (
          typeof family !== "string" ||
          family.trim() === "" ||
          family.length > LIMITS.fontFamilyLength ||
          !FONT_FAMILY.test(family)
        )
          error(
            "font.family",
            `must be font names separated by commas (letters, digits, spaces, quotes and hyphens; at most ${LIMITS.fontFamilyLength} characters)`,
          );
      }
    }
  }
  number("vibrancy", value.vibrancy, LIMITS.vibrancy.min, LIMITS.vibrancy.max);
  if (value.density !== undefined && value.density !== "comfortable" && value.density !== "compact")
    error("density", "must be comfortable or compact");

  if (problems.length > 0) return { theme: null, problems };
  const theme = value as unknown as ThemeFile;

  // Contrast.
  for (const appearance of APPEARANCES) {
    for (const result of contrastResults(theme, appearance)) {
      if (result.level === "pass") continue;
      const what = ROLE_INFO[result.role].label;
      problems.push({
        severity: result.level,
        path: `colors.${appearance}.${result.role}`,
        message:
          result.role === "border"
            ? `${what} on the panel is ${formatRatio(result.ratio)}; high-contrast themes need ${result.target}:1 so edges stay visible`
            : `${what} on ${GROUND_LABEL[result.ground]} is ${formatRatio(result.ratio)}; ${
                result.level === "error" ? "needs" : "WCAG AA asks for"
              } ${result.level === "error" ? (theme.highContrast ? result.high : result.required) : result.target}:1`,
      });
    }
  }
  const errors = problems.some((problem) => problem.severity === "error");
  return { theme: errors ? null : theme, problems };
}

/** Parses and checks the text of a theme file. */
export function readTheme(text: string): { theme: ThemeFile | null; problems: ThemeProblem[] } {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (error) {
    return {
      theme: null,
      problems: [
        {
          severity: "error",
          path: "",
          message: `not JSON: ${error instanceof Error ? error.message : String(error)}`,
        },
      ],
    };
  }
  return validateTheme(value);
}

/** "colors.dark.text: …" lines for people. */
export function describeProblems(problems: readonly ThemeProblem[]): string[] {
  return problems.map((problem) =>
    problem.path ? `${problem.path}: ${problem.message}` : problem.message,
  );
}
