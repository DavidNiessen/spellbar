import { applyAppearance, applyReducedMotion } from "@spellbar/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockSettingsBackend } from "../ipc/mockSettings";
import "../styles/global.css";
import { createTauriSettingsBackend, type SettingsBackend } from "./backend";
import { SettingsApp } from "./SettingsApp";

const env = readEnv();

const backend: SettingsBackend =
  env.host === "tauri"
    ? createTauriSettingsBackend(env.platform)
    : createMockSettingsBackend({ latencyMs: 20 });

// The look the settings file asks for, then every change of it.
let stopFollowing = applyAppearance(env.appearance.theme);
applyReducedMotion(env.appearance.reduceMotion);
backend.onSettingsChanged(({ settings }) => {
  stopFollowing();
  stopFollowing = applyAppearance(settings.appearance.theme);
  applyReducedMotion(settings.appearance.reduceMotion);
});

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from settings.html");

createRoot(container).render(
  <StrictMode>
    <SettingsApp backend={backend} platform={env.platform} initialPage={env.page} />
  </StrictMode>,
);
