// Builds the bar for the website's live demo: the same React UI the app shows, run in a
// browser with the in-memory backend the development server uses (it is chosen whenever the
// page is not inside the app). website/scripts/prepare.mjs runs it with `--outDir`.

import { resolve } from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  root: import.meta.dirname,
  // Served from a folder of the website, wherever the website itself is served.
  base: "./",
  plugins: [react()],
  build: {
    target: "es2022",
    minify: "oxc",
    reportCompressedSize: false,
    // One chunk for the whole bar: the demo loads only when a visitor asks for it.
    chunkSizeWarningLimit: 1024,
    rollupOptions: { input: { demo: resolve(import.meta.dirname, "index.html") } },
  },
});
