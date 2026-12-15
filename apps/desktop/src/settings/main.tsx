import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockSettingsBackend } from "../ipc/mockSettings";
import { followLook } from "../look";
import "../styles/global.css";
import { createTauriSettingsBackend, type SettingsBackend } from "./backend";
import { SettingsApp } from "./SettingsApp";

const env = readEnv();

const backend: SettingsBackend =
  env.host === "tauri"
    ? createTauriSettingsBackend(env.platform)
    : createMockSettingsBackend({ latencyMs: 20 });

// The look the settings file asks for (appearance and theme), then every change of it.
followLook(env.appearance, env.themeSource, {
  themeSource: (id) => backend.themeSource(id),
  onLookChanged: (listener) =>
    backend.onSettingsChanged(({ settings }) => listener(settings.appearance)),
  onThemesChanged: (listener) => backend.onThemesChanged(listener),
});

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from settings.html");

createRoot(container).render(
  <StrictMode>
    <SettingsApp
      backend={backend}
      platform={env.platform}
      initialPage={env.page}
      initialRow={env.row}
    />
  </StrictMode>,
);
