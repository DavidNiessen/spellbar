import { applyAppearance, applyReducedMotion } from "@spellbar/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockChatBackend, SAMPLE_CHATS } from "../ipc/mockChat";
import "../styles/global.css";
import { type ChatBackend, createTauriChatBackend } from "./backend";
import { ChatApp } from "./ChatApp";

const env = readEnv();

const backend: ChatBackend =
  env.host === "tauri"
    ? createTauriChatBackend()
    : createMockChatBackend({
        latencyMs: 20,
        wordMs: 60,
        chats: SAMPLE_CHATS,
        target: { conversation: SAMPLE_CHATS[0]?.id ?? null, attachment: null },
        clipboard: "Text from the clipboard",
      });

applyAppearance(env.appearance.theme);
applyReducedMotion(env.appearance.reduceMotion);

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from chat.html");

createRoot(container).render(
  <StrictMode>
    <ChatApp backend={backend} platform={env.platform} />
  </StrictMode>,
);
