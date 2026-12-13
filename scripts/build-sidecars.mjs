#!/usr/bin/env node
// Builds the sidecar executables the app ships next to its own, and puts them where the Tauri
// bundler looks for them: apps/desktop/src-tauri/binaries/<name>-<target triple>[.exe].
//
// Release builds run it before `tauri build --config src-tauri/tauri.sidecars.conf.json`
// (`pnpm --filter @spellbar/desktop tauri:build`). Development builds need neither: Cargo puts
// the sidecars next to the app in the target folder, where the app finds them (build the AI
// sidecar once with `cargo build -p spellbar-ai-host`).
//
// The AI sidecar links llama.cpp, built from source with CMake and a C++ compiler. It runs on
// the CPU everywhere and on the GPU through Metal on macOS; `--ai-gpu vulkan` or
// `--ai-gpu cuda` adds that backend on Windows and Linux (the Vulkan SDK or the CUDA toolkit
// must be installed where it is built).
//
// Usage: node scripts/build-sidecars.mjs [--target <triple>] [--ai-gpu vulkan|cuda]

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const SIDECARS = ["spellbar-plugin-host", "spellbar-ai-host"];
const GPU_BACKENDS = ["vulkan", "cuda"];

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const { values } = parseArgs({
  options: { target: { type: "string" }, "ai-gpu": { type: "string" } },
});
const gpu = values["ai-gpu"];
if (gpu !== undefined && !GPU_BACKENDS.includes(gpu)) {
  throw new Error(`--ai-gpu takes ${GPU_BACKENDS.join(" or ")}, not ${gpu}`);
}

function hostTriple() {
  const info = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
  const line = info.split("\n").find((entry) => entry.startsWith("host: "));
  if (!line) throw new Error("rustc -vV did not name the host triple");
  return line.slice("host: ".length).trim();
}

const triple = values.target ?? process.env.TAURI_ENV_TARGET_TRIPLE ?? hostTriple();
const extension = triple.includes("windows") ? ".exe" : "";
const targetDir = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const binaries = join(root, "apps", "desktop", "src-tauri", "binaries");
mkdirSync(binaries, { recursive: true });

for (const name of SIDECARS) {
  const features = name === "spellbar-ai-host" && gpu ? ["--features", gpu] : [];
  execFileSync(
    "cargo",
    ["build", "--release", "--locked", "-p", name, "--target", triple, ...features],
    { cwd: root, stdio: "inherit" },
  );
  const built = join(targetDir, triple, "release", `${name}${extension}`);
  const bundled = join(binaries, `${name}-${triple}${extension}`);
  copyFileSync(built, bundled);
  process.stdout.write(`${name}: ${bundled}\n`);
}
