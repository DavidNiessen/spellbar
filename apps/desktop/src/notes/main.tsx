import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { readEnv } from "../env";
import { createMockNotesBackend, SAMPLE_NOTES } from "../ipc/mockNotes";
import { followLook } from "../look";
import "../styles/global.css";
import { createTauriNotesBackend, type NotesBackend } from "./backend";
import { NotesApp } from "./NotesApp";

const env = readEnv();

const backend: NotesBackend =
  env.host === "tauri"
    ? createTauriNotesBackend()
    : createMockNotesBackend({ latencyMs: 15, notes: SAMPLE_NOTES });

// The look the settings file asks for, then every change of it.
followLook(env.appearance, env.themeSource, backend);

const container = document.getElementById("root");
if (!container) throw new Error("Root element #root is missing from notes.html");

createRoot(container).render(
  <StrictMode>
    <NotesApp backend={backend} platform={env.platform} />
  </StrictMode>,
);
