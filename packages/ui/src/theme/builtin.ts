/**
 * The themes that ship with Spellbar: the default one and high contrast (SET-9), plus the
 * extras that are also listed in the official marketplace. The extras are read from
 * `themes/<id>/theme.json` at the repository's root, so the store and the app share one file.
 */

import ember from "../../../../themes/spellbar.ember/theme.json";
import grove from "../../../../themes/spellbar.grove/theme.json";
import midnight from "../../../../themes/spellbar.midnight/theme.json";
import paper from "../../../../themes/spellbar.paper/theme.json";
import defaultTheme from "./builtin/default.json";
import highContrast from "./builtin/high-contrast.json";
import { DEFAULT_THEME_ID, type ThemeFile } from "./format";

/** Built-in themes, in the order the gallery shows them. */
export const BUILTIN_THEMES: readonly ThemeFile[] = [
  defaultTheme,
  highContrast,
  paper,
  grove,
  ember,
  midnight,
] as ThemeFile[];

/** A built-in theme by ID. */
export function builtinTheme(id: string): ThemeFile | undefined {
  return BUILTIN_THEMES.find((theme) => theme.id === id);
}

/** The default theme. */
export const DEFAULT_THEME = builtinTheme(DEFAULT_THEME_ID) as ThemeFile;
