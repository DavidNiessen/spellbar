/**
 * Puts a theme on a window: `data-theme` (light or dark), the theme's tokens as custom
 * properties on the document element, and `data-density`. Following the system: the
 * appearance when the preference is "system", and the high-contrast theme instead of the
 * default one when the system asks for more contrast (SET-9). With the system's forced colors
 * on, colors are left to the system.
 *
 * Switching themes fades the colors over (`data-theme-switching` turns on short color
 * transitions for a moment); with reduced motion, from the system or Spellbar's own setting,
 * the change is instant. View transitions would cross-fade too, but WebKitGTK crashes in them
 * in transparent windows, so they are not used.
 */

import type { AppearancePreference } from "../appearance";
import { BUILTIN_THEMES, builtinTheme, DEFAULT_THEME } from "./builtin";
import {
  type Appearance,
  appearanceFor,
  DEFAULT_THEME_ID,
  HIGH_CONTRAST_THEME_ID,
  type ThemeFile,
} from "./format";
import { type ThemeTokens, themeTokens } from "./tokens";
import { readTheme } from "./validate";

/** What a window shows. */
export interface Look {
  preference: AppearancePreference;
  reduceMotion: boolean;
  theme: ThemeFile;
}

/** The theme with `id`: from `source` (a theme file's text) when given, else built in. */
export function resolveTheme(id: string, source: string | null | undefined): ThemeFile {
  if (source) {
    const { theme } = readTheme(source);
    if (theme) return theme;
  }
  return builtinTheme(id) ?? DEFAULT_THEME;
}

const media = (query: string): MediaQueryList | null =>
  typeof window !== "undefined" && typeof window.matchMedia === "function"
    ? window.matchMedia(query)
    : null;

/** The appearance and theme a look shows right now, given the system's settings. */
export function currentLook(look: Look): { theme: ThemeFile; appearance: Appearance } {
  const system: Appearance = media("(prefers-color-scheme: light)")?.matches ? "light" : "dark";
  const wanted = look.preference === "system" ? system : look.preference;
  const theme =
    look.theme.id === DEFAULT_THEME_ID && media("(prefers-contrast: more)")?.matches
      ? (BUILTIN_THEMES.find((entry) => entry.id === HIGH_CONTRAST_THEME_ID) ?? look.theme)
      : look.theme;
  return { theme, appearance: appearanceFor(theme, wanted) };
}

/** The custom properties the last `applyLook` set, per element, to clear on the next one. */
const written = new WeakMap<HTMLElement, string[]>();

function write(root: HTMLElement, tokens: ThemeTokens | null, colors: boolean) {
  for (const name of written.get(root) ?? []) root.style.removeProperty(name);
  const names: string[] = [];
  for (const [key, value] of Object.entries(tokens ?? {})) {
    // Forced colors: keep the system's colors, still apply sizes and radii.
    if (!colors && !/^(text-(xs|sm|md|lg|xl|2xl)|radius-|bar-|font-)/.test(key)) continue;
    const name = `--g-${key}`;
    root.style.setProperty(name, value);
    names.push(name);
  }
  written.set(root, names);
}

/** Whether motion is reduced, by Spellbar's setting or the system's. */
export function motionReduced(reduceMotion: boolean): boolean {
  return reduceMotion || media("(prefers-reduced-motion: reduce)")?.matches === true;
}

/** How long colors take to fade to a new theme; `tokens.css` uses the same. */
export const THEME_FADE_MS = 180;

/** The pending end of a fade, per element. */
const fading = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

/**
 * Applies `look` to `root` and keeps following the system until the returned function is
 * called. `transition` fades the colors over from what was shown before.
 */
export function applyLook(
  look: Look,
  root: HTMLElement = document.documentElement,
  options: { transition?: boolean } = {},
): () => void {
  const paint = () => {
    const { theme, appearance } = currentLook(look);
    const forced = media("(forced-colors: active)")?.matches === true;
    root.dataset.theme = appearance;
    root.dataset.density = theme.density ?? "comfortable";
    root.dataset.themeId = theme.id;
    write(root, themeTokens(theme, appearance), !forced);
    if (look.reduceMotion) root.dataset.reduceMotion = "";
    else delete root.dataset.reduceMotion;
  };
  if (options.transition && !motionReduced(look.reduceMotion)) {
    clearTimeout(fading.get(root));
    root.dataset.themeSwitching = "";
    paint();
    fading.set(
      root,
      setTimeout(() => {
        delete root.dataset.themeSwitching;
        fading.delete(root);
      }, THEME_FADE_MS + 60),
    );
  } else {
    paint();
  }
  const queries = [
    "(prefers-color-scheme: light)",
    "(prefers-contrast: more)",
    "(forced-colors: active)",
  ]
    .map(media)
    .filter((query): query is MediaQueryList => query !== null);
  for (const query of queries) query.addEventListener("change", paint);
  return () => {
    for (const query of queries) query.removeEventListener("change", paint);
  };
}
