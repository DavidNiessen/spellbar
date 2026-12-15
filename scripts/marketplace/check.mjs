#!/usr/bin/env node
// `pnpm marketplace:check`: the checks every submission to the official marketplace passes,
// locally and in CI (.github/workflows/marketplace.yml runs exactly this).
//
//   pnpm marketplace:check                     every plugin and theme of the catalogue
//   pnpm marketplace:check --base origin/master  only what changed since the base branch,
//                                              with the capability diff against it
//   pnpm marketplace:check --plugin acme.timer only these plugins or themes (repeatable)
//
// Options:
//   --report <file>       write the Markdown report (the pull request comment) there
//   --labels <file>       write the labels for the pull request there, as a JSON list
//   --no-external         skip plugins listed by git URL (they need the network)
//   --write-codeowners    rewrite the generated block of .github/CODEOWNERS and stop

import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { labels, markdownReport } from "./lib/capabilities.mjs";
import {
  CATALOGUE_FILE,
  classifySource,
  codeownersBlock,
  folderProblems,
  readCatalogue,
  withCodeownersBlock,
} from "./lib/catalogue.mjs";
import {
  changedPaths,
  fetchCommit,
  installExternal,
  resolveRemoteRef,
  run,
  showFile,
} from "./lib/git.mjs";
import { checkPlugin } from "./lib/plugin.mjs";
import { checkTheme, themeFolderProblems } from "./lib/theme.mjs";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const extensionsDir = join(repoRoot, "extensions");
const themesDir = join(repoRoot, "themes");
const codeownersFile = join(repoRoot, ".github", "CODEOWNERS");
const cliBin = join(repoRoot, "packages", "cli", "bin", "spellbar-plugin.js");

const color = process.stdout.isTTY && !process.env.NO_COLOR;
const paint = (code) => (text) => (color ? `\u001b[${code}m${text}\u001b[0m` : text);
const red = paint(31);
const green = paint(32);
const yellow = paint(33);
const dim = paint(2);
const bold = paint(1);
const say = (text = "") => process.stdout.write(`${text}\n`);
const counted = (count, noun) => `${count} ${noun}${count === 1 ? "" : "s"}`;

function parse() {
  const { values } = parseArgs({
    options: {
      base: { type: "string" },
      plugin: { type: "string", multiple: true },
      report: { type: "string" },
      labels: { type: "string" },
      external: { type: "boolean", default: true },
      "write-codeowners": { type: "boolean" },
      help: { type: "boolean", short: "h" },
    },
    allowNegative: true,
    strict: true,
  });
  return values;
}

/** The catalogue at `base`, or null. Before it moved to the root it was in extensions/. */
function baseCatalogue(base) {
  const text =
    showFile(repoRoot, base, CATALOGUE_FILE) ??
    showFile(repoRoot, base, `extensions/${CATALOGUE_FILE}`);
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

/**
 * The checks every marketplace runs (`spellbar-plugin marketplace check`): the file against
 * schemas/marketplace.v1.json, duplicate IDs, and each listed folder's manifest and ID.
 */
function marketplaceFormatProblems(cli) {
  const result = run(cli[0], [...cli.slice(1), "marketplace", "check", repoRoot], {
    env: { NO_COLOR: "1", FORCE_COLOR: "0" },
  });
  if (result.ok) return [];
  return [
    {
      path: "",
      message: `spellbar-plugin marketplace check failed:\n${result.output.trim()}`,
    },
  ];
}

/** Builds the plugin tool if this checkout has not yet. */
function ensureCli() {
  if (existsSync(join(repoRoot, "packages", "cli", "dist"))) return;
  const build = run(process.execPath, [join(repoRoot, "packages", "cli", "scripts", "build.mjs")]);
  if (!build.ok) throw new Error(`building the plugin tool failed:\n${build.output}`);
}

function printProblems(problems) {
  for (const problem of problems) {
    const where = [problem.file, problem.line].filter(Boolean).join(":");
    const tag = problem.severity === "error" ? red("error") : yellow("warning");
    const message = problem.message
      .replace(/```\n?/g, "")
      .trimEnd()
      .replaceAll("\n", "\n      ");
    say(`    ${tag} ${where ? `${where} ` : ""}${dim(problem.rule ?? "")} ${message}`);
  }
}

async function main() {
  const options = parse();
  if (options.help) {
    say(
      readFileSync(fileURLToPath(import.meta.url), "utf8")
        .split("\n")
        .slice(1, 16)
        .map((line) => line.replace(/^\/\/ ?/, ""))
        .join("\n"),
    );
    return 0;
  }
  ensureCli();
  const cli = [process.execPath, cliBin];
  const { catalogue, problems: catalogueProblems } = readCatalogue(repoRoot);
  const general = catalogueProblems.map((problem) => ({
    severity: "error",
    file: CATALOGUE_FILE,
    rule: "catalogue",
    message: problem.path ? `${problem.path}: ${problem.message}` : problem.message,
  }));
  if (catalogue) {
    for (const problem of marketplaceFormatProblems(cli)) {
      general.push({
        severity: "error",
        file: CATALOGUE_FILE,
        rule: "format",
        message: problem.message,
      });
    }
    for (const problem of folderProblems(catalogue, extensionsDir)) {
      general.push({
        severity: "error",
        file: `extensions/${problem.path}`,
        rule: "catalogue",
        message: problem.message,
      });
    }
    for (const problem of themeFolderProblems(catalogue, themesDir)) {
      general.push({
        severity: "error",
        file: `themes/${problem.path}`,
        rule: "catalogue",
        message: problem.message,
      });
    }
    const block = codeownersBlock(catalogue);
    const current = existsSync(codeownersFile) ? readFileSync(codeownersFile, "utf8") : "";
    const wanted = withCodeownersBlock(current, block);
    if (options["write-codeowners"]) {
      writeFileSync(codeownersFile, wanted);
      say(`${green("✓")} wrote ${relative(repoRoot, codeownersFile)}`);
      return 0;
    }
    if (wanted !== current) {
      general.push({
        severity: "error",
        file: ".github/CODEOWNERS",
        rule: "codeowners",
        message:
          "does not match the catalogue's plugins and maintainers: run pnpm marketplace:check --write-codeowners",
      });
    }
  }

  // Which plugins to check: all, the ones named, or the ones changed since the base branch.
  const entries = catalogue?.plugins ?? [];
  const previousCatalogue = options.base ? baseCatalogue(options.base) : null;
  const previousEntries = new Map(
    (previousCatalogue?.plugins ?? []).map((entry) => [entry.id, entry]),
  );
  const themeEntries = catalogue?.themes ?? [];
  let selected = entries;
  let selectedThemes = themeEntries;
  if (options.plugin?.length) {
    const unknown = options.plugin.filter(
      (id) => ![...entries, ...themeEntries].some((entry) => entry.id === id),
    );
    for (const id of unknown) {
      general.push({
        severity: "error",
        rule: "catalogue",
        message: `${id} is not in the catalogue`,
      });
    }
    selected = entries.filter((entry) => options.plugin.includes(entry.id));
    selectedThemes = themeEntries.filter((entry) => options.plugin.includes(entry.id));
  } else if (options.base) {
    const changed = changedPaths(repoRoot, options.base);
    const folders = new Set(
      changed.filter((path) => path.startsWith("extensions/")).map((path) => path.split("/")[1]),
    );
    const toolingChanged = changed.some((path) =>
      ["scripts/marketplace/", "packages/cli/", "packages/api/", "schemas/"].some((prefix) =>
        path.startsWith(prefix),
      ),
    );
    selected = entries.filter(
      (entry) =>
        toolingChanged ||
        folders.has(entry.id) ||
        JSON.stringify(previousEntries.get(entry.id)) !== JSON.stringify(entry),
    );
    const themeFolders = new Set(
      changed.filter((path) => path.startsWith("themes/")).map((path) => path.split("/")[1]),
    );
    const previousThemes = new Map(
      (previousCatalogue?.themes ?? []).map((entry) => [entry.id, entry]),
    );
    const themeToolingChanged =
      toolingChanged || changed.some((path) => path.startsWith("packages/ui/src/theme/"));
    selectedThemes = themeEntries.filter(
      (entry) =>
        themeToolingChanged ||
        themeFolders.has(entry.id) ||
        JSON.stringify(previousThemes.get(entry.id)) !== JSON.stringify(entry),
    );
  }

  const results = [];
  for (const entry of selected) {
    const source = classifySource(entry.source);
    const before = previousEntries.get(entry.id);
    say(
      `${bold(entry.id)} ${dim(typeof entry.source === "string" ? entry.source : `${source.url}@${source.ref}`)}`,
    );
    const log = (step) => say(dim(`  · ${step}`));
    if (source.kind === "path") {
      const root = join(extensionsDir, entry.id);
      let previous = null;
      if (options.base) {
        const text = showFile(repoRoot, options.base, `extensions/${entry.id}/spellbar.json`);
        previous = text ? JSON.parse(text) : null;
      }
      results.push(
        checkPlugin({
          id: entry.id,
          root,
          cli,
          previous: options.base ? previous : undefined,
          requireDist: true,
          signOffs: entry.signOffs,
          log,
        }),
      );
      continue;
    }
    if (source.kind !== "github" && source.kind !== "git") continue;
    const external = {
      label:
        source.kind === "github" ? `${source.repo}@${source.ref}` : `${source.url}@${source.ref}`,
      link:
        source.kind === "github"
          ? `https://github.com/${source.repo}/tree/${source.commit}`
          : source.url,
      bumped:
        before !== undefined && JSON.stringify(before.source) !== JSON.stringify(entry.source),
    };
    if (!options.external) {
      say(dim("  skipped: --no-external"));
      continue;
    }
    const scratch = mkdtempSync(join(tmpdir(), "spellbar-external-"));
    try {
      log(`fetch ${source.commit.slice(0, 12)}`);
      const resolved = resolveRemoteRef(source.url, source.ref);
      const pinProblems = [];
      if (resolved === null) {
        pinProblems.push({
          severity: "error",
          rule: "pin",
          message: `${source.ref} does not exist in ${source.url}`,
        });
      } else if (resolved !== source.commit) {
        pinProblems.push({
          severity: "error",
          rule: "pin",
          message: `${source.ref} points at ${resolved}, not the pinned ${source.commit}`,
        });
      }
      const root = join(scratch, "plugin");
      fetchCommit(source.url, source.commit, root);
      let previous = null;
      if (options.base && before && typeof before.source === "object") {
        const old = classifySource(before.source);
        const oldRoot = join(scratch, "previous");
        try {
          fetchCommit(old.url, old.commit, oldRoot);
          previous = JSON.parse(readFileSync(join(oldRoot, "spellbar.json"), "utf8"));
        } catch {
          previous = null;
        }
      }
      log("install (no scripts)");
      const install = installExternal(root, repoRoot);
      const result = checkPlugin({
        id: entry.id,
        root,
        cli,
        previous: options.base ? previous : undefined,
        requireDist: false,
        external,
        signOffs: entry.signOffs,
        log,
      });
      result.problems.unshift(...pinProblems);
      if (!install.ok) {
        result.problems.unshift({
          severity: "error",
          rule: "install",
          message: install.output.trim().split("\n").slice(-20).join("\n"),
        });
      }
      results.push(result);
    } catch (error) {
      results.push({
        id: entry.id,
        version: null,
        isNew: before === undefined,
        external,
        sha256: null,
        diff: [],
        problems: [{ severity: "error", rule: "fetch", message: error.message }],
      });
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  }
  for (const entry of selectedThemes) {
    const source = classifySource(entry.source);
    say(
      `${bold(entry.id)} ${dim(typeof entry.source === "string" ? entry.source : `${source.url}@${source.ref}`)} ${dim("theme")}`,
    );
    const log = (step) => say(dim(`  · ${step}`));
    if (source.kind === "path") {
      results.push(checkTheme({ id: entry.id, root: join(themesDir, entry.id), cli, log }));
      continue;
    }
    if (source.kind !== "github" && source.kind !== "git") continue;
    if (!options.external) {
      say(dim("  skipped: --no-external"));
      continue;
    }
    const scratch = mkdtempSync(join(tmpdir(), "spellbar-theme-"));
    try {
      log(`fetch ${source.commit.slice(0, 12)}`);
      const root = join(scratch, "theme");
      fetchCommit(source.url, source.commit, root);
      results.push(checkTheme({ id: entry.id, root, cli, log }));
    } catch (error) {
      results.push({
        id: entry.id,
        kind: "theme",
        version: null,
        isNew: false,
        sha256: null,
        diff: [],
        problems: [{ severity: "error", rule: "fetch", message: error.message }],
      });
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  }
  // Without a base, nothing is "new": the diff then lists no changes.
  for (const result of results) {
    if (!options.base) {
      result.isNew = false;
      result.diff = [];
    }
  }

  say();
  if (general.length > 0) {
    say(bold("Catalogue"));
    printProblems(general);
  }
  for (const result of results) {
    const errors = result.problems.filter((problem) => problem.severity === "error").length;
    const mark = errors > 0 ? red("✗") : green("✓");
    say(
      `${mark} ${bold(result.id)} ${dim(result.version ?? "")}${result.sha256 ? dim(`  sha256 ${result.sha256}`) : ""}`,
    );
    printProblems(result.problems);
  }
  const all = [...results];
  if (general.length > 0)
    all.unshift({ id: "catalogue", diff: [], problems: general, version: null });
  if (options.report) {
    writeFileSync(options.report, markdownReport(all, { base: options.base }));
    say(dim(`report: ${options.report}`));
  }
  if (options.labels) writeFileSync(options.labels, `${JSON.stringify(labels(all))}\n`);
  const failed = all.some((result) =>
    result.problems.some((problem) => problem.severity === "error"),
  );
  say();
  say(
    failed
      ? red("Marketplace check failed")
      : green(
          `Marketplace check passed (${counted(results.filter((result) => result.kind !== "theme").length, "plugin")}, ${counted(results.filter((result) => result.kind === "theme").length, "theme")})`,
        ),
  );
  return failed ? 1 : 0;
}

main().then(
  (code) => {
    process.exitCode = code;
  },
  (error) => {
    process.stderr.write(`${error.stack ?? error}\n`);
    process.exitCode = 2;
  },
);
