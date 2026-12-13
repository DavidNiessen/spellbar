import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createTauriLookSource, STATIC_LOOK_SOURCE } from "../ipc/look";
import { createMockChatBackend, SAMPLE_CHATS } from "../ipc/mockChat";
import { followLook } from "../look";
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

// The look the settings file asks for (appearance, theme, motion), then every change of it.
followLook(
  env.appearance,
  env.themeSource,
  env.host === "tauri" ? createTauriLookSource() : STATIC_LOOK_SOURCE,
);

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from chat.html");

createRoot(container).render(
  <StrictMode>
    <ChatApp backend={backend} platform={env.platform} />
  </StrictMode>,
);
