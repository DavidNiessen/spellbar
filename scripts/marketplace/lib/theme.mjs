// Every check of one theme of the official marketplace (EXT-10): the theme file with the
// app's rules (`spellbar-plugin theme check`: schema, bounds and contrast), its licence, and
// the listing's assets: README, changelog and screenshots.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { run } from "./git.mjs";
import { licenseAccepted } from "./licenses.mjs";
import { changelogProblems, screenshotProblems } from "./plugin.mjs";

/** A theme's file in its folder. */
export const THEME_FILE = "theme.json";
/** The largest theme file. */
export const MAX_THEME_BYTES = 256 * 1024;

/** The theme folders in `themes/`: every folder but dotfiles. */
export function themeFolders(themesDir) {
  if (!existsSync(themesDir)) return [];
  return readdirSync(themesDir)
    .filter((name) => !name.startsWith("."))
    .filter((name) => statSync(join(themesDir, name)).isDirectory())
    .sort();
}

/** Folders in `themes/` without a theme file or without a catalogue entry. */
export function themeFolderProblems(catalogue, themesDir) {
  const problems = [];
  const listed = new Set(
    (catalogue?.themes ?? [])
      .filter((entry) => typeof entry?.source === "string")
      .map((entry) => entry.id),
  );
  for (const folder of themeFolders(themesDir)) {
    if (!existsSync(join(themesDir, folder, THEME_FILE))) {
      problems.push({ path: folder, message: `has no ${THEME_FILE}` });
    } else if (!listed.has(folder)) {
      problems.push({
        path: folder,
        message: `is not in spellbar-marketplace.json: add { "id": "${folder}", "source": "themes/${folder}" } under "themes"`,
      });
    }
  }
  return problems;
}

/**
 * Checks the theme at `root`. `cli` runs the plugin tool (`[command, ...args]`). Returns a
 * result shaped like a plugin's, so reports list both alike.
 */
export function checkTheme({ id, root, cli, log = () => {} }) {
  const problems = [];
  const file = join(root, THEME_FILE);
  let theme = null;
  if (!existsSync(file)) {
    problems.push({ severity: "error", file: THEME_FILE, rule: "theme", message: "missing" });
  } else {
    if (statSync(file).size > MAX_THEME_BYTES) {
      problems.push({
        severity: "error",
        file: THEME_FILE,
        rule: "theme",
        message: `larger than ${MAX_THEME_BYTES / 1024} KB`,
      });
    }
    log("theme check");
    const result = run(cli[0], [...cli.slice(1), "theme", "check", root], {
      env: { NO_COLOR: "1", FORCE_COLOR: "0" },
    });
    const output = result.output.trim();
    if (!result.ok) {
      problems.push({ severity: "error", file: THEME_FILE, rule: "theme", message: output });
    } else if (/\bwarning\b/.test(output)) {
      problems.push({ severity: "warning", file: THEME_FILE, rule: "contrast", message: output });
    }
    try {
      theme = JSON.parse(readFileSync(file, "utf8"));
    } catch {
      // The theme check reported it.
    }
  }
  if (theme && theme.id !== id) {
    problems.push({
      severity: "error",
      file: THEME_FILE,
      rule: "theme",
      message: `has the ID ${theme.id}; the folder and the catalogue say ${id}`,
    });
  }
  if (theme && !licenseAccepted(theme.license)) {
    problems.push({
      severity: "error",
      file: THEME_FILE,
      rule: "license",
      message: theme.license
        ? `"${theme.license}" is not one of the licences listed in extensions/CONTRIBUTING.md`
        : 'needs a "license", one of the licences listed in extensions/CONTRIBUTING.md',
    });
  }
  log("assets");
  if (!existsSync(join(root, "README.md"))) {
    problems.push({
      severity: "error",
      file: "README.md",
      rule: "assets",
      message: "missing: say what the theme looks like and who it is for",
    });
  }
  problems.push(
    ...changelogProblems(root, typeof theme?.version === "string" ? theme.version : null),
  );
  problems.push(...screenshotProblems(root, "the bar in the theme"));
  return {
    id,
    kind: "theme",
    version: typeof theme?.version === "string" ? theme.version : null,
    isNew: false,
    sha256: null,
    diff: [],
    problems,
  };
}
