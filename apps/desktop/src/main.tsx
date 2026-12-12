import { applyAppearance, applyReducedMotion } from "@spellbar/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AlertApp } from "./alert/AlertApp";
import { BarApp } from "./bar/BarApp";
import { reportEmojiSupport } from "./emoji/support";
import { readEnv } from "./env";
import { HudApp } from "./hud/HudApp";
import type { Backend } from "./ipc/backend";
import { createMockBackend } from "./ipc/mock";
import { createTauriBackend } from "./ipc/tauri";
import { PickerApp } from "./picker/PickerApp";
import "./styles/global.css";

const env = readEnv();

const backend: Backend =
  env.host === "tauri"
    ? createTauriBackend(env.platform)
    : createMockBackend({ latencyMs: 20, favorites: ["apps:terminal", "apps:web-browser"] });

// The look the settings file asks for, then every change of it.
let stopFollowing = applyAppearance(env.appearance.theme);
applyReducedMotion(env.appearance.reduceMotion);
backend.onAppearanceChanged((appearance) => {
  stopFollowing();
  stopFollowing = applyAppearance(appearance.theme);
  applyReducedMotion(appearance.reduceMotion);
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
    ) : (
      <BarApp
        backend={backend}
        platform={env.platform}
        vibrancy={env.vibrancy}
        startShown={env.host === "browser"}
      />
    )}
  </StrictMode>,
);
