import { resolve } from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// Tauri expects a fixed dev server port and must be able to see Rust-side errors.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host ?? false,
    ...(host ? { hmr: { protocol: "ws", host, port: 1421 } } : {}),
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    target: "es2022",
    minify: process.env.TAURI_ENV_DEBUG ? false : "oxc",
    sourcemap: Boolean(process.env.TAURI_ENV_DEBUG),
    // The bar, HUD and focus bar share index.html; the settings, onboarding, chat, translator
    // and note windows have their own.
    rolldownOptions: {
      input: {
        main: resolve(import.meta.dirname, "index.html"),
        settings: resolve(import.meta.dirname, "settings.html"),
        onboarding: resolve(import.meta.dirname, "onboarding.html"),
        chat: resolve(import.meta.dirname, "chat.html"),
        translator: resolve(import.meta.dirname, "translator.html"),
        notes: resolve(import.meta.dirname, "notes.html"),
      },
      output: {
        // The note editor is the one heavy dependency. CodeMirror's core, its language
        // packages and the Lezer parsers (with the HTML, CSS and JavaScript grammars that
        // Markdown embeds) go in chunks of their own, so no chunk passes the size warning.
        // Priorities keep each module in the most specific group: without them a language
        // package would pull its dependencies, CodeMirror's core included, into its chunk.
        codeSplitting: {
          groups: [
            { name: "lezer", test: /node_modules[\\/]@lezer[\\/]/, priority: 3 },
            {
              name: "codemirror",
              test: /node_modules[\\/](@codemirror[\\/](?!lang-)|style-mod|w3c-keyname|crelt)/,
              priority: 2,
            },
            {
              name: "codemirror-languages",
              test: /node_modules[\\/]@codemirror[\\/]lang-/,
              priority: 1,
            },
          ],
        },
      },
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["src/test/setup.ts"],
  },
});
