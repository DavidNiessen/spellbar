// Git and process helpers: the base branch's files, and external plugins fetched at their
// pinned commit.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** Runs a program; returns its exit status and output. Never throws for a failing program. */
export function run(command, args, { cwd, env, input, timeout = 10 * 60 * 1000 } = {}) {
  const result = spawnSync(command, args, {
    cwd,
    env: { ...process.env, ...env },
    input,
    encoding: "utf8",
    timeout,
    maxBuffer: 64 * 1024 * 1024,
  });
  return {
    ok: result.status === 0,
    status: result.status,
    stdout: result.stdout ?? "",
    stderr: result.stderr ?? "",
    output: `${result.stdout ?? ""}${result.stderr ?? ""}${result.error ? `\n${result.error.message}` : ""}`,
  };
}

/** A file at `ref` in the repository at `cwd`, or null when it does not exist there. */
export function showFile(cwd, ref, path) {
  const result = run("git", ["show", `${ref}:${path}`], { cwd });
  return result.ok ? result.stdout : null;
}

/** Paths changed between the merge base of `base` and the working tree. */
export function changedPaths(cwd, base) {
  const mergeBase = run("git", ["merge-base", base, "HEAD"], { cwd });
  const from = mergeBase.ok ? mergeBase.stdout.trim() : base;
  const committed = run("git", ["diff", "--name-only", from], { cwd });
  if (!committed.ok) throw new Error(`git diff against ${base} failed: ${committed.output.trim()}`);
  const untracked = run("git", ["ls-files", "--others", "--exclude-standard"], { cwd });
  return [...committed.stdout.split("\n"), ...untracked.stdout.split("\n")].filter(Boolean);
}

/** The commit `ref` names in the remote repository at `url` (tags peeled), or null. */
export function resolveRemoteRef(url, ref) {
  const result = run(
    "git",
    ["ls-remote", "--", url, ref, `refs/tags/${ref}^{}`, `refs/heads/${ref}`],
    {
      env: { GIT_TERMINAL_PROMPT: "0" },
      timeout: 120 * 1000,
    },
  );
  if (!result.ok) return null;
  const lines = result.stdout
    .split("\n")
    .filter(Boolean)
    .map((line) => line.split("\t"));
  const peeled = lines.find(([, name]) => name === `refs/tags/${ref}^{}`);
  const exact = lines.find(
    ([, name]) => name === `refs/tags/${ref}` || name === `refs/heads/${ref}`,
  );
  return (peeled ?? exact ?? lines[0])?.[0] ?? null;
}

/**
 * Fetches exactly `commit` of the repository at `url` into `folder` (a new, empty folder) and
 * checks it out. No hooks run, nothing is installed.
 */
export function fetchCommit(url, commit, folder) {
  mkdirSync(folder, { recursive: true });
  const git = (...args) =>
    run("git", ["-c", "core.hooksPath=/dev/null", "-c", "advice.detachedHead=false", ...args], {
      cwd: folder,
      env: { GIT_TERMINAL_PROMPT: "0" },
      timeout: 5 * 60 * 1000,
    });
  for (const args of [
    ["init", "--quiet"],
    ["remote", "add", "origin", url],
    ["fetch", "--quiet", "--depth", "1", "origin", commit],
    ["checkout", "--quiet", "--detach", "FETCH_HEAD"],
  ]) {
    const result = git(...args);
    if (!result.ok) throw new Error(`git ${args[0]} failed: ${result.output.trim()}`);
  }
  const head = git("rev-parse", "HEAD").stdout.trim();
  if (head !== commit) throw new Error(`fetched ${head}, not the pinned ${commit}`);
}

/**
 * Installs an external plugin's dependencies without running their scripts, against this
 * repository's SDK and CLI: the marketplace checks a plugin with the SDK it will run with.
 */
export function installExternal(folder, repoRoot) {
  const file = join(folder, "package.json");
  if (!existsSync(file)) return { ok: true, output: "" };
  const pkg = JSON.parse(readFileSync(file, "utf8"));
  const linked = ["@spellbar/api", "@spellbar/cli"];
  for (const field of ["dependencies", "devDependencies"]) {
    for (const name of linked) delete pkg[field]?.[name];
  }
  writeFileSync(file, `${JSON.stringify(pkg, null, 2)}\n`);
  const install = run(
    "pnpm",
    ["install", "--ignore-scripts", "--no-frozen-lockfile", "--config.confirmModulesPurge=false"],
    { cwd: folder, env: { CI: "1" } },
  );
  if (!install.ok) return install;
  mkdirSync(join(folder, "node_modules", "@spellbar"), { recursive: true });
  for (const name of linked) {
    const target = join(folder, "node_modules", name);
    if (!existsSync(target)) {
      symlinkSync(join(repoRoot, "packages", name.split("/")[1]), target, "junction");
    }
  }
  return install;
}
