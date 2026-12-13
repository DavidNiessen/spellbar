#!/usr/bin/env node
// Runs the AI evaluation suites (crates/spellbar-builtins/evals) against a model: builds the
// AI sidecar and the `spellbar-ai-eval` runner, then runs it with the arguments given.
//
//   pnpm ai:eval --model ~/models/model.gguf
//   pnpm ai:eval --provider ollama --provider-model llama3.2 --suite tools
//   pnpm ai:eval --debug --list
//
// Release builds by default, since llama.cpp is slow without optimisation; `--debug` builds
// the development profile instead. Every other argument goes to the runner (`--help` lists
// them). The runner exits with 1 when `--min-pass-rate` is not met.

import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2).filter((arg) => arg !== "--");
const debug = args.includes("--debug");
const runnerArgs = args.filter((arg) => arg !== "--debug");
const profile = debug ? [] : ["--release"];

function cargo(cargoArgs, env = process.env) {
  const result = spawnSync("cargo", cargoArgs, { cwd: root, stdio: "inherit", env });
  if (result.error) throw result.error;
  return result.status ?? 1;
}

const built = cargo([
  "build",
  ...profile,
  "-p",
  "spellbar-ai-host",
  "-p",
  "spellbar-builtins",
  "--bin",
  "spellbar-ai-host",
  "--bin",
  "spellbar-ai-eval",
]);
if (built !== 0) process.exit(built);

const targetDir = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const exe = process.platform === "win32" ? ".exe" : "";
const binDir = join(targetDir, debug ? "debug" : "release");
const result = spawnSync(join(binDir, `spellbar-ai-eval${exe}`), runnerArgs, {
  cwd: root,
  stdio: "inherit",
  env: { ...process.env, SPELLBAR_AI_HOST: join(binDir, `spellbar-ai-host${exe}`) },
});
if (result.error) throw result.error;
process.exit(result.status ?? 1);
