import { applyAppearance, applyReducedMotion } from "@glinto/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockOnboardingBackend } from "../ipc/mockOnboarding";
import "../styles/global.css";
import { createTauriOnboardingBackend, type OnboardingBackend } from "./backend";
import { OnboardingApp } from "./OnboardingApp";

const env = readEnv();

const backend: OnboardingBackend =
  env.host === "tauri"
    ? createTauriOnboardingBackend(env.platform)
    : createMockOnboardingBackend({
        latencyMs: 20,
        session: new URLSearchParams(window.location.search).get("session") ?? undefined,
      });

// The look the settings file asks for, then every change of it.
let stopFollowing = applyAppearance(env.appearance.theme);
applyReducedMotion(env.appearance.reduceMotion);
backend.onSettingsChanged(({ settings }) => {
  stopFollowing();
  stopFollowing = applyAppearance(settings.appearance.theme);
  applyReducedMotion(settings.appearance.reduceMotion);
});

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from onboarding.html");

createRoot(container).render(
  <StrictMode>
    <OnboardingApp backend={backend} platform={env.platform} />
  </StrictMode>,
);
