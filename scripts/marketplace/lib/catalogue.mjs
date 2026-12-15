// The official marketplace's `spellbar-marketplace.json` at the repository's root: reading it,
// the rules the official marketplace adds to the marketplace format, and the CODEOWNERS lines
// it implies.
//
// The format itself (schemas/marketplace.v1.json, duplicate IDs, plugin folders and their
// manifests) is checked by `spellbar-plugin marketplace check`, the same check every
// marketplace runs; this file holds only what is stricter here.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { SIGN_OFF_CAPABILITIES } from "./capabilities.mjs";

/** The marketplace file, at the repository's root. */
export const CATALOGUE_FILE = "spellbar-marketplace.json";
/** The plugin manifest's file name. */
export const MANIFEST_FILE = "spellbar.json";
/** The owner of everything in the official marketplace. */
export const OWNER = "DavidNiessen";
/** Where in-repo plugins and themes live, relative to the repository's root. */
export const FOLDERS = { plugins: "extensions", themes: "themes" };

const COMMIT = /^[0-9a-f]{40}$/;
const REF = /^(?!.*\.\.)(?!\/)(?!.*\/$)[A-Za-z0-9._/-]{1,200}$/;

/** Whether `value` is a plain object. */
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);

/**
 * Reads the marketplace file at `repoRoot`. Problems are `{ path, message }`; the catalogue is
 * `null` when the file is missing or not JSON.
 */
export function readCatalogue(repoRoot) {
  const file = join(repoRoot, CATALOGUE_FILE);
  if (!existsSync(file)) {
    return { catalogue: null, problems: [{ path: "", message: `${CATALOGUE_FILE} is missing` }] };
  }
  try {
    const catalogue = JSON.parse(readFileSync(file, "utf8"));
    return { catalogue, problems: validateCatalogue(catalogue) };
  } catch (error) {
    return { catalogue: null, problems: [{ path: "", message: `not JSON: ${error.message}` }] };
  }
}

/** The source of an entry as `{ kind, ... }`, with `url` for git sources. */
export function classifySource(source) {
  if (typeof source === "string") return { kind: "path", path: source };
  if (!isObject(source)) return { kind: "invalid" };
  switch (source.type) {
    case "github":
      return { kind: "github", ...source, url: `https://github.com/${source.repo}.git` };
    case "git":
      return { kind: "git", ...source };
    case "bundle":
      return { kind: "bundle", ...source };
    default:
      return { kind: "invalid" };
  }
}

function validateSource(source, id, path, problems, kind) {
  const classified = classifySource(source);
  const add = (message, at = path) => problems.push({ path: at, message });
  switch (classified.kind) {
    case "invalid":
      // The schema check names it.
      return;
    case "path": {
      const expected = `${FOLDERS[kind]}/${id}`;
      if (source !== expected) {
        add(
          `${kind === "themes" ? "a theme" : "a plugin"} of this repository lives in "${expected}"`,
        );
      }
      return;
    }
    case "bundle":
      add("the official marketplace builds every plugin from source; bundle sources are refused");
      return;
    case "github":
    case "git":
      break;
  }
  if (classified.kind === "git" && !/^https:\/\/[^\s@]+$/.test(source.url ?? "")) {
    add("must be an https URL without credentials", `${path}.url`);
  }
  if (source.path !== undefined) {
    add("external plugins keep spellbar.json at their repository's root", `${path}.path`);
  }
  // External plugins are pinned twice: the tag the author released and the commit it names.
  if (typeof source.ref !== "string" || !REF.test(source.ref)) {
    add("external plugins name the tag or branch they come from", `${path}.ref`);
  }
  if (typeof source.commit !== "string" || !COMMIT.test(source.commit)) {
    add("external plugins are pinned to a full commit ID in lowercase", `${path}.commit`);
  }
}

/** A plugin entry's `signOffs`: capabilities that take one, each with why it is needed. */
function validateSignOffs(signOffs, path, add) {
  if (!isObject(signOffs)) {
    add(path, "must map capabilities to why the plugin needs them");
    return;
  }
  for (const [key, reason] of Object.entries(signOffs)) {
    if (!SIGN_OFF_CAPABILITIES.includes(key)) {
      add(`${path}.${key}`, `only ${SIGN_OFF_CAPABILITIES.join(", ")} take a sign-off`);
    } else if (typeof reason !== "string" || reason.trim() === "") {
      add(`${path}.${key}`, "must say why the plugin needs it");
    }
  }
}

/**
 * The official marketplace's own rules, on top of the marketplace format; `[]` when the
 * catalogue follows them.
 */
export function validateCatalogue(catalogue) {
  const problems = [];
  const add = (path, message) => problems.push({ path, message });
  if (!isObject(catalogue)) {
    add("", "must be an object");
    return problems;
  }
  if (catalogue.name !== "spellbar") add("name", 'the official marketplace is named "spellbar"');
  if (typeof catalogue.description !== "string" || catalogue.description.trim() === "") {
    add("description", "must say what the marketplace is");
  }
  const ids = new Set();
  for (const kind of ["plugins", "themes"]) {
    const list = Array.isArray(catalogue[kind]) ? catalogue[kind] : [];
    let previous = "";
    list.forEach((entry, index) => {
      const path = `${kind}[${index}]`;
      if (!isObject(entry) || typeof entry.id !== "string") return;
      if (ids.has(entry.id)) add(`${path}.id`, `${entry.id} is listed twice`);
      ids.add(entry.id);
      if (entry.id < previous) {
        add(`${path}.id`, `keep the list sorted: ${entry.id} goes before ${previous}`);
      }
      previous = entry.id;
      validateSource(entry.source, entry.id, `${path}.source`, problems, kind);
      if (entry.signOffs !== undefined) validateSignOffs(entry.signOffs, `${path}.signOffs`, add);
    });
  }
  return problems;
}

/** The plugin folders in `extensions/`: every folder but dotfiles and node_modules. */
export function pluginFolders(extensionsDir) {
  if (!existsSync(extensionsDir)) return [];
  return readdirSync(extensionsDir)
    .filter((name) => !name.startsWith(".") && name !== "node_modules")
    .filter((name) => statSync(join(extensionsDir, name)).isDirectory())
    .sort();
}

/** Folders in `extensions/` without a manifest or without a catalogue entry. */
export function folderProblems(catalogue, extensionsDir) {
  const problems = [];
  const listed = new Set(
    (catalogue?.plugins ?? [])
      .filter((entry) => typeof entry?.source === "string")
      .map((entry) => entry.id),
  );
  for (const folder of pluginFolders(extensionsDir)) {
    if (!existsSync(join(extensionsDir, folder, MANIFEST_FILE))) {
      problems.push({ path: folder, message: `has no ${MANIFEST_FILE}` });
    } else if (!listed.has(folder)) {
      problems.push({
        path: folder,
        message: `is not in ${CATALOGUE_FILE}: add { "id": "${folder}", "source": "${FOLDERS.plugins}/${folder}" }`,
      });
    }
  }
  return problems;
}

const CODEOWNERS_START =
  "# --- Marketplace plugins: generated by `pnpm marketplace:check --write-codeowners` ---";
const CODEOWNERS_END = "# --- End of marketplace plugins ---";

/** The CODEOWNERS lines of in-repo plugins and themes: the owner, then their maintainers. */
export function codeownersBlock(catalogue) {
  const lines = [CODEOWNERS_START];
  for (const kind of ["plugins", "themes"]) {
    for (const entry of catalogue?.[kind] ?? []) {
      if (typeof entry?.source !== "string") continue;
      const owners = [OWNER, ...(entry.maintainers ?? []).filter((login) => login !== OWNER)];
      lines.push(`/${FOLDERS[kind]}/${entry.id}/ ${owners.map((login) => `@${login}`).join(" ")}`);
    }
  }
  lines.push(CODEOWNERS_END);
  return lines.join("\n");
}

/** `text` with its generated block replaced by `block` (or the block added at the end). */
export function withCodeownersBlock(text, block) {
  const start = text.indexOf(CODEOWNERS_START);
  const end = text.indexOf(CODEOWNERS_END);
  if (start === -1 || end === -1 || end < start) {
    return `${text.trimEnd()}\n\n${block}\n`;
  }
  return `${text.slice(0, start)}${block}${text.slice(end + CODEOWNERS_END.length)}`;
}
