import { applyAppearance, applyReducedMotion } from "@spellbar/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockTranslatorBackend } from "../ipc/mockTranslator";
import "../styles/global.css";
import { createTauriTranslatorBackend, type TranslatorBackend } from "./backend";
import { TranslatorApp } from "./TranslatorApp";

const env = readEnv();

const backend: TranslatorBackend =
  env.host === "tauri"
    ? createTauriTranslatorBackend()
    : createMockTranslatorBackend({
        latencyMs: 20,
        wordMs: 60,
        open: {
          text: "Good morning! The meeting moves to Thursday at ten.",
          from: "selection",
          target: null,
        },
      });

applyAppearance(env.appearance.theme);
applyReducedMotion(env.appearance.reduceMotion);

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from translator.html");

createRoot(container).render(
  <StrictMode>
    <TranslatorApp backend={backend} platform={env.platform} />
  </StrictMode>,
);
