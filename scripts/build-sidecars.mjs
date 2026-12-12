#!/usr/bin/env node
// Builds the sidecar executables the app ships next to its own, and puts them where the Tauri
// bundler looks for them: apps/desktop/src-tauri/binaries/<name>-<target triple>[.exe].
//
// Release builds run it before `tauri build --config src-tauri/tauri.sidecars.conf.json`
// (`pnpm --filter @spellbar/desktop tauri:build`). Development builds need neither: Cargo puts
// spellbar-plugin-host next to the app in the target folder, where the app finds it.
//
// Usage: node scripts/build-sidecars.mjs [--target <triple>]

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const SIDECARS = ["spellbar-plugin-host"];

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const { values } = parseArgs({ options: { target: { type: "string" } } });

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
  execFileSync("cargo", ["build", "--release", "--locked", "-p", name, "--target", triple], {
    cwd: root,
    stdio: "inherit",
  });
  const built = join(targetDir, triple, "release", `${name}${extension}`);
  const bundled = join(binaries, `${name}-${triple}${extension}`);
  copyFileSync(built, bundled);
  process.stdout.write(`${name}: ${bundled}\n`);
}
