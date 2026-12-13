import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockOnboardingBackend } from "../ipc/mockOnboarding";
import { followLook } from "../look";
import "../styles/global.css";
import { createTauriOnboardingBackend, type OnboardingBackend } from "./backend";
import { isStepId } from "./flow";
import { OnboardingApp } from "./OnboardingApp";
import type { PermissionKind } from "./types";

function isPermissionKind(value: string): value is PermissionKind {
  return ["accessibility", "inputMonitoring", "fullDiskAccess", "contacts", "calendars"].includes(
    value,
  );
}

const env = readEnv();
// The browser preview can start at a step and pretend a session and grants:
// `?step=permissions&session=macos&granted=accessibility`.
const params = new URLSearchParams(window.location.search);
const step = env.host === "browser" ? params.get("step") : null;

const backend: OnboardingBackend =
  env.host === "tauri"
    ? createTauriOnboardingBackend(env.platform)
    : createMockOnboardingBackend({
        latencyMs: 20,
        session: params.get("session") ?? undefined,
        granted: (params.get("granted") ?? "").split(",").filter(isPermissionKind),
      });

// The look the settings file asks for (appearance and theme), then every change of it.
followLook(env.appearance, env.themeSource, {
  themeSource: (id) => backend.themeSource(id),
  onLookChanged: (listener) =>
    backend.onSettingsChanged(({ settings }) => listener(settings.appearance)),
  onThemesChanged: (listener) => backend.onThemesChanged(listener),
});

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from onboarding.html");

createRoot(container).render(
  <StrictMode>
    <OnboardingApp
      backend={backend}
      platform={env.platform}
      {...(isStepId(step) ? { initialStep: step } : {})}
    />
  </StrictMode>,
);
