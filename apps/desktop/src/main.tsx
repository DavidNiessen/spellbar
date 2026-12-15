import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AlertApp } from "./alert/AlertApp";
import { BarApp } from "./bar/BarApp";
import { reportEmojiSupport } from "./emoji/support";
import { readEnv } from "./env";
import { createTauriFocusBackend } from "./focus/backend";
import { FocusBarApp } from "./focus/FocusBarApp";
import { HudApp } from "./hud/HudApp";
import type { Backend } from "./ipc/backend";
import { createMockBackend } from "./ipc/mock";
import { createMockFocusBackend } from "./ipc/mockFocus";
import { createTauriBackend } from "./ipc/tauri";
import { followLook } from "./look";
import { PickerApp } from "./picker/PickerApp";
import { DesktopWidgetApp } from "./widgets/DesktopWidgetApp";
import { DockApp } from "./widgets/DockApp";
import "./styles/global.css";

const env = readEnv();

const backend: Backend =
  env.host === "tauri"
    ? createTauriBackend(env.platform)
    : createMockBackend({
        latencyMs: 20,
        favorites: ["apps:terminal", "apps:web-browser"],
        bar: env.bar,
        widgets: [
          { instance: "w1", widget: "builtin:clock", size: "small" },
          { instance: "w2", widget: "builtin:calendar", size: "medium" },
          { instance: "w3", widget: "builtin:system", size: "small" },
        ],
        widgetLayout: {
          desktop: [
            {
              placement: { instance: "w4", widget: "builtin:world-clock", size: "medium" },
              level: "desktop",
              locked: false,
            },
          ],
          dock: {
            items: [
              { instance: "w5", widget: "builtin:timers", size: "small" },
              { instance: "w6", widget: "builtin:system", size: "small" },
            ],
          },
        },
      });

// The look the settings file asks for (appearance and theme), then every change of it.
followLook(env.appearance, env.themeSource, {
  themeSource: (id) => backend.themeSource(id),
  onLookChanged: (listener) => backend.onAppearanceChanged(listener),
  onThemesChanged: (listener) => backend.onThemesChanged(listener),
  onThemePreview: (listener) => backend.onThemePreview(listener),
});

if (env.view === "bar") {
  // After the first paint, so measuring fonts never delays the bar. Not every webview has
  // requestIdleCallback.
  const later: (task: () => void) => void =
    "requestIdleCallback" in window
      ? (task) => requestIdleCallback(task)
      : (task) => setTimeout(task, 300);
  later(() => {
    reportEmojiSupport(backend).catch((error: unknown) =>
      console.warn("could not measure the emoji font", error),
    );
  });
}

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from index.html");

createRoot(container).render(
  <StrictMode>
    {env.view === "hud" ? (
      <HudApp backend={backend} />
    ) : env.view === "picker" ? (
      <PickerApp backend={backend} />
    ) : env.view === "alert" ? (
      <AlertApp backend={backend} />
    ) : env.view === "desktop-widget" ? (
      <DesktopWidgetApp backend={backend} instance={env.instance ?? ""} />
    ) : env.view === "dock" ? (
      <DockApp backend={backend} />
    ) : env.view === "focus-bar" ? (
      <FocusBarApp
        backend={env.host === "tauri" ? createTauriFocusBackend() : createMockFocusBackend()}
      />
    ) : (
      <BarApp
        backend={backend}
        platform={env.platform}
        vibrancy={env.vibrancy}
        startShown={env.host === "browser"}
        preferences={env.bar}
      />
    )}
  </StrictMode>,
);
