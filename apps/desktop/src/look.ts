import { type AppearancePreference, applyLook, DEFAULT_THEME_ID, resolveTheme } from "@spellbar/ui";

/** The appearance settings a window follows: light, dark or system, the theme and motion. */
export interface LookSettings {
  theme: AppearancePreference;
  reduceMotion: boolean;
  themeId: string;
}

/** What a window needs from the main process to follow the look. */
export interface LookSource {
  /** The file of theme `id` when it is not built in; `null` for built-in themes. */
  themeSource(id: string): Promise<string | null>;
  /** Calls `listener` with the appearance settings whenever the settings file changes. */
  onLookChanged(listener: (look: LookSettings) => void): () => void;
  /** Calls `listener` when theme files changed on disk, were saved, installed or removed. */
  onThemesChanged(listener: () => void): () => void;
  /**
   * Calls `listener` with a theme to show for a moment (the bar's Change Theme list previews
   * the selected theme), or `null` to show the settings' theme again.
   */
  onThemePreview?(listener: (themeId: string | null) => void): () => void;
}

function sameLook(a: LookSettings, b: LookSettings): boolean {
  return a.theme === b.theme && a.reduceMotion === b.reduceMotion && a.themeId === b.themeId;
}

/**
 * Applies the look the settings file asks for to this window, then follows every change: of
 * the settings, of the system's appearance and contrast, and of theme files. The first paint
 * uses the theme file the main process injected, so a window never flashes the default
 * theme; later changes fade over unless motion is reduced. Returns a function that stops.
 */
export function followLook(
  initial: LookSettings,
  initialSource: string | null,
  source: LookSource,
  root: HTMLElement = document.documentElement,
): () => void {
  let settings = initial;
  // A theme shown for a moment instead of the settings' one; it ends when the settings name it.
  let preview: string | null = null;
  const shown = (): LookSettings => (preview ? { ...settings, themeId: preview } : settings);
  let painted = initial;
  let stop = applyLook(
    {
      preference: initial.theme,
      reduceMotion: initial.reduceMotion,
      theme: resolveTheme(initial.themeId || DEFAULT_THEME_ID, initialSource),
    },
    root,
  );
  // Only the newest request paints, should answers arrive out of order.
  let generation = 0;
  const repaint = async (next: LookSettings) => {
    const mine = ++generation;
    painted = next;
    let text: string | null = null;
    try {
      text = await source.themeSource(next.themeId || DEFAULT_THEME_ID);
    } catch (error) {
      console.warn("could not read the theme file", error);
    }
    if (mine !== generation) return;
    stop();
    stop = applyLook(
      {
        preference: next.theme,
        reduceMotion: next.reduceMotion,
        theme: resolveTheme(next.themeId || DEFAULT_THEME_ID, text),
      },
      root,
      { transition: true },
    );
  };
  const follow = () => {
    const target = shown();
    if (!sameLook(target, painted)) void repaint(target);
  };
  const offLook = source.onLookChanged((next) => {
    settings = next;
    if (preview === next.themeId) preview = null;
    follow();
  });
  const offThemes = source.onThemesChanged(() => void repaint(shown()));
  const offPreview = source.onThemePreview?.((themeId) => {
    preview = themeId;
    follow();
  });
  return () => {
    generation++;
    offLook();
    offThemes();
    offPreview?.();
    stop();
  };
}
