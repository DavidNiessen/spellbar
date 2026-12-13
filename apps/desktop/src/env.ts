import { type AppearancePreference, detectPlatform, type Platform } from "@spellbar/ui";

/** Which window this webview renders. */
export type View =
  | "bar"
  | "hud"
  | "settings"
  | "onboarding"
  | "chat"
  | "picker"
  | "alert"
  | "desktop-widget"
  | "dock";

/** The look the settings file asks for. */
export interface Appearance {
  theme: AppearancePreference;
  reduceMotion: boolean;
}

/** Facts about the host, injected by the main process before the first paint. */
export interface SpellbarEnv {
  view: View;
  platform: Platform;
  /** True when the OS draws a translucent material behind the window. */
  vibrancy: boolean;
  /** The appearance from the settings file, when the window was created. */
  appearance: Appearance;
  /** The settings page to open first (settings window only). */
  page: string | null;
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
  extra?: { page?: string | null; instance?: string | null } | null;
}

declare global {
  interface Window {
    __SPELLBAR__?: Injected;
  }
}

const DEFAULT_APPEARANCE: Appearance = { theme: "system", reduceMotion: false };

/**
 * Reads the environment. Outside the app (vite dev server, tests, screenshots) it falls back
 * to query parameters: `?view=hud&platform=macos&vibrancy=1&theme=dark&page=clipboard`; the
 * settings and onboarding pages (`settings.html`, `onboarding.html`) are their own views.
 */
export function readEnv(location: Location = window.location): SpellbarEnv {
  const injected = window.__SPELLBAR__;
  if (injected) {
    return {
      view: injected.view,
      platform: injected.platform,
      vibrancy: injected.vibrancy,
      appearance: injected.appearance ?? DEFAULT_APPEARANCE,
      page: injected.extra?.page ?? null,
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
    },
    page: params.get("page"),
    instance: params.get("instance"),
    host: "browser",
  };
}

function viewOf(pathname: string, asked: string | null): View {
  if (pathname.endsWith("/settings.html") || asked === "settings") return "settings";
  if (pathname.endsWith("/onboarding.html") || asked === "onboarding") return "onboarding";
  if (pathname.endsWith("/chat.html") || asked === "chat") return "chat";
  return asked === "hud" ||
    asked === "picker" ||
    asked === "alert" ||
    asked === "desktop-widget" ||
    asked === "dock"
    ? asked
    : "bar";
}
