import { detectPlatform, type Platform } from "@glinto/ui";

/** Which window this webview renders. */
export type View = "bar" | "hud";

/** Facts about the host, injected by the main process before the first paint. */
export interface GlintoEnv {
  view: View;
  platform: Platform;
  /** True when the OS draws a translucent material behind the window. */
  vibrancy: boolean;
  /** "tauri" inside the app; "browser" when the UI runs in a plain browser for development. */
  host: "tauri" | "browser";
}

declare global {
  interface Window {
    __GLINTO__?: Omit<GlintoEnv, "host">;
  }
}

/**
 * Reads the environment. Outside the app (vite dev server, tests, screenshots) it falls back
 * to query parameters: `?view=hud&platform=macos&vibrancy=1`.
 */
export function readEnv(location: Location = window.location): GlintoEnv {
  const injected = window.__GLINTO__;
  if (injected) return { ...injected, host: "tauri" };

  const params = new URLSearchParams(location.search);
  const platform = params.get("platform");
  return {
    view: params.get("view") === "hud" ? "hud" : "bar",
    platform:
      platform === "macos" || platform === "windows" || platform === "linux"
        ? platform
        : detectPlatform(),
    vibrancy: params.get("vibrancy") === "1",
    host: "browser",
  };
}
