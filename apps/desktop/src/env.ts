import {
  type AppearancePreference,
  DEFAULT_THEME_ID,
  detectPlatform,
  type Platform,
} from "@spellbar/ui";

/** Which window this webview renders. */
export type View =
  | "bar"
  | "hud"
  | "settings"
  | "onboarding"
  | "chat"
  | "translator"
  | "notes"
  | "focus-bar"
  | "picker"
  | "alert"
  | "desktop-widget"
  | "dock";

/** The look the settings file asks for. */
export interface Appearance {
  theme: AppearancePreference;
  reduceMotion: boolean;
  /** The theme's ID (EXT-10). */
  themeId: string;
}

/** How the bar behaves, from the `[bar]` table of the settings file. */
export interface BarPreferences {
  /** Only the search field until there is something to show below it (BAR-11). */
  compact: boolean;
}

export const DEFAULT_BAR_PREFERENCES: BarPreferences = { compact: false };

/** Facts about the host, injected by the main process before the first paint. */
export interface SpellbarEnv {
  view: View;
  platform: Platform;
  /** True when the OS draws a translucent material behind the window. */
  vibrancy: boolean;
  /** The appearance from the settings file, when the window was created. */
  appearance: Appearance;
  /** The file of the theme in use when it is not built in, for the first paint. */
  themeSource: string | null;
  /** The bar's preferences when the window was created. */
  bar: BarPreferences;
  /** The settings page to open first (settings window only). */
  page: string | null;
  /** A row of that page to scroll to, by its anchor, such as a plugin in Extensions. */
  row: string | null;
  /** The placement a desktop widget's window shows. */
  instance: string | null;
  /** "tauri" inside the app; "browser" when the UI runs in a plain browser for development. */
  host: "tauri" | "browser";
}

/** What the main process injects as `window.__SPELLBAR__`. */
interface Injected {
  view: View;
  platform: Platform;
  vibrancy: boolean;
  appearance?: Appearance;
  bar?: Partial<BarPreferences>;
  themeSource?: string | null;
  /** The user's home folder, for showing paths as `~/…` (see `paths.ts`). */
  home?: string | null;
  extra?: { page?: string | null; row?: string | null; instance?: string | null } | null;
}

declare global {
  interface Window {
    __SPELLBAR__?: Injected;
  }
}

const DEFAULT_APPEARANCE: Appearance = {
  theme: "system",
  reduceMotion: false,
  themeId: DEFAULT_THEME_ID,
};

/**
 * Reads the environment. Outside the app (vite dev server, tests, screenshots) it falls back
 * to query parameters: `?view=hud&platform=macos&vibrancy=1&theme=dark&themeId=spellbar.ember&page=clipboard`; the
 * settings and onboarding pages (`settings.html`, `onboarding.html`) are their own views.
 */
export function readEnv(location: Location = window.location): SpellbarEnv {
  const injected = window.__SPELLBAR__;
  if (injected) {
    return {
      view: injected.view,
      platform: injected.platform,
      vibrancy: injected.vibrancy,
      appearance: { ...DEFAULT_APPEARANCE, ...injected.appearance },
      themeSource: injected.themeSource ?? null,
      bar: barPreferences(injected.bar),
      page: injected.extra?.page ?? null,
      row: injected.extra?.row ?? null,
      instance: injected.extra?.instance ?? null,
      host: "tauri",
    };
  }

  const params = new URLSearchParams(location.search);
  const platform = params.get("platform");
  const view = params.get("view");
  const theme = params.get("theme");
  return {
    view: viewOf(location.pathname, view),
    platform:
      platform === "macos" || platform === "windows" || platform === "linux"
        ? platform
        : detectPlatform(),
    vibrancy: params.get("vibrancy") === "1",
    appearance: {
      theme: theme === "light" || theme === "dark" ? theme : "system",
      reduceMotion: params.get("reduceMotion") === "1",
      themeId: params.get("themeId") ?? DEFAULT_THEME_ID,
    },
    themeSource: null,
    bar: { ...DEFAULT_BAR_PREFERENCES, compact: params.get("compact") === "1" },
    page: params.get("page"),
    row: params.get("row"),
    instance: params.get("instance"),
    host: "browser",
  };
}

/** The bar's preferences from the settings, with defaults for what is missing. */
export function barPreferences(bar: Partial<BarPreferences> | undefined): BarPreferences {
  return { compact: bar?.compact ?? DEFAULT_BAR_PREFERENCES.compact };
}

function viewOf(pathname: string, asked: string | null): View {
  if (pathname.endsWith("/settings.html") || asked === "settings") return "settings";
  if (pathname.endsWith("/onboarding.html") || asked === "onboarding") return "onboarding";
  if (pathname.endsWith("/chat.html") || asked === "chat") return "chat";
  if (pathname.endsWith("/translator.html") || asked === "translator") return "translator";
  if (pathname.endsWith("/notes.html") || asked === "notes") return "notes";
  return asked === "hud" ||
    asked === "focus-bar" ||
    asked === "picker" ||
    asked === "alert" ||
    asked === "desktop-widget" ||
    asked === "dock"
    ? asked
    : "bar";
}
