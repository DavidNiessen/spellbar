import { applyAppearance } from "@glinto/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BarApp } from "./bar/BarApp";
import { readEnv } from "./env";
import { HudApp } from "./hud/HudApp";
import type { Backend } from "./ipc/backend";
import { createMockBackend } from "./ipc/mock";
import { createTauriBackend } from "./ipc/tauri";
import "./styles/global.css";

const env = readEnv();
applyAppearance("system");

const backend: Backend =
  env.host === "tauri" ? createTauriBackend(env.platform) : createMockBackend({ latencyMs: 20 });

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from index.html");

createRoot(container).render(
  <StrictMode>
    {env.view === "hud" ? (
      <HudApp backend={backend} />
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
