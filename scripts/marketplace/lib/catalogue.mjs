// The official catalogue, `extensions/spellbar-marketplace.json`: reading it, the rules the
// official marketplace adds to the marketplace format, and the CODEOWNERS lines it implies.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

/** The catalogue's file name inside `extensions/`. */
export const CATALOGUE_FILE = "spellbar-marketplace.json";
/** The plugin manifest's file name. */
export const MANIFEST_FILE = "spellbar.json";
/** The owner of everything in the official marketplace. */
export const OWNER = "DavidNiessen";

const ID = /^[a-z0-9]+(?:-[a-z0-9]+)*(?:\.[a-z0-9]+(?:-[a-z0-9]+)*)+$/;
const COMMIT = /^[0-9a-f]{40}$/;
const GITHUB_REPO = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})\/[A-Za-z0-9._-]{1,100}$/;
const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9]|-(?=[A-Za-z0-9])){0,38}$/;
const REF = /^(?!.*\.\.)(?!\/)(?!.*\/$)[A-Za-z0-9._/-]{1,200}$/;
const NAME = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/**
 * Reads the catalogue. Problems are `{ path, message }`; the catalogue is `null` when the file
 * is missing or not JSON.
 */
export function readCatalogue(extensionsDir) {
  const file = join(extensionsDir, CATALOGUE_FILE);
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

/** Whether `value` is a plain object. */
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);

function unknownKeys(value, allowed, path, problems) {
  for (const key of Object.keys(value)) {
    if (!allowed.includes(key)) {
      problems.push({ path: path ? `${path}.${key}` : key, message: `unknown key "${key}"` });
    }
  }
}

/** The source of an entry as `{ kind, ... }`, or a problem message. */
export function classifySource(source) {
  if (typeof source === "string") {
    return { kind: "path", path: source };
  }
  if (!isObject(source)) return { kind: "invalid", message: "must be a path or an object" };
  switch (source.type) {
    case "github":
      return { kind: "github", ...source, url: `https://github.com/${source.repo}.git` };
    case "git":
      return { kind: "git", ...source };
    case "bundle":
      return { kind: "bundle", ...source };
    default:
      return { kind: "invalid", message: `unknown source type ${JSON.stringify(source.type)}` };
  }
}

function validateSource(source, id, path, problems, kind = "plugins") {
  const classified = classifySource(source);
  const add = (message, at = path) => problems.push({ path: at, message });
  switch (classified.kind) {
    case "invalid":
      add(classified.message);
      return;
    case "path": {
      // Plugins live next to the catalogue, themes in the repository's themes/ folder.
      const expected = kind === "themes" ? `../themes/${id}` : `./${id}`;
      if (source !== expected)
        add(
          `${kind === "themes" ? "a theme" : "a plugin"} of this repository lives in "${expected}"`,
        );
      return;
    }
    case "bundle":
      add("the official marketplace builds every plugin from source; bundle sources are refused");
      return;
    case "github":
      unknownKeys(source, ["type", "repo", "ref", "commit"], path, problems);
      if (typeof source.repo !== "string" || !GITHUB_REPO.test(source.repo)) {
        add('must be "owner/repository"', `${path}.repo`);
      }
      break;
    case "git":
      unknownKeys(source, ["type", "url", "ref", "commit"], path, problems);
      if (typeof source.url !== "string" || !/^https:\/\/[^\s@]+\.git$/.test(source.url)) {
        add("must be an https URL ending in .git, without credentials", `${path}.url`);
      }
      break;
  }
  // External plugins are pinned twice: the tag the author released and the commit it names.
  if (typeof source.ref !== "string" || !REF.test(source.ref)) {
    add("external plugins name the tag or branch they come from", `${path}.ref`);
  }
  if (typeof source.commit !== "string" || !COMMIT.test(source.commit)) {
    add("external plugins are pinned to a full 40-character commit SHA", `${path}.commit`);
  }
}

/** The official marketplace's rules for its catalogue; `[]` when it follows them. */
export function validateCatalogue(catalogue) {
  const problems = [];
  const add = (path, message) => problems.push({ path, message });
  if (!isObject(catalogue)) {
    add("", "must be an object");
    return problems;
  }
  unknownKeys(
    catalogue,
    ["$schema", "name", "title", "owner", "description", "plugins", "themes"],
    "",
    problems,
  );
  if (typeof catalogue.name !== "string" || !NAME.test(catalogue.name)) {
    add("name", "lowercase words joined by hyphens");
  }
  for (const key of ["title", "description"]) {
    if (typeof catalogue[key] !== "string" || catalogue[key].trim() === "") {
      add(key, "must be a non-empty string");
    }
  }
  if (!isObject(catalogue.owner) || typeof catalogue.owner.name !== "string") {
    add("owner", "must be an object with a name");
  }
  for (const kind of ["plugins", "themes"]) {
    const list = catalogue[kind] ?? [];
    if (!Array.isArray(list)) {
      add(kind, "must be a list");
      continue;
    }
    const seen = new Set();
    let previous = "";
    list.forEach((entry, index) => {
      const path = `${kind}[${index}]`;
      if (!isObject(entry)) {
        add(path, "must be an object");
        return;
      }
      unknownKeys(entry, ["id", "source", "maintainers"], path, problems);
      if (typeof entry.id !== "string" || !ID.test(entry.id) || entry.id.length > 64) {
        add(`${path}.id`, "a lowercase reverse-DNS ID such as acme.issues, at most 64 characters");
        return;
      }
      if (seen.has(entry.id)) add(`${path}.id`, `${entry.id} is listed twice`);
      seen.add(entry.id);
      if (entry.id < previous)
        add(`${path}.id`, `keep the list sorted: ${entry.id} goes before ${previous}`);
      previous = entry.id;
      validateSource(entry.source, entry.id, `${path}.source`, problems, kind);
      if (entry.maintainers !== undefined) {
        if (!Array.isArray(entry.maintainers)) {
          add(`${path}.maintainers`, "must be a list of GitHub user names");
        } else {
          entry.maintainers.forEach((login, at) => {
            if (typeof login !== "string" || !LOGIN.test(login)) {
              add(`${path}.maintainers[${at}]`, "a GitHub user name, without @");
            }
          });
        }
      }
    });
  }
  return problems;
}

/** The plugin folders in `extensions/`: every folder with a manifest. */
export function pluginFolders(extensionsDir) {
  if (!existsSync(extensionsDir)) return [];
  return readdirSync(extensionsDir)
    .filter((name) => !name.startsWith(".") && name !== "node_modules")
    .filter((name) => statSync(join(extensionsDir, name)).isDirectory())
    .sort();
}

/** Folders without a catalogue entry, entries without a folder, and folders without a manifest. */
export function folderProblems(catalogue, extensionsDir) {
  const problems = [];
  const listed = new Map(
    (catalogue?.plugins ?? [])
      .filter((entry) => typeof entry?.source === "string")
      .map((entry) => [entry.id, entry]),
  );
  for (const folder of pluginFolders(extensionsDir)) {
    if (!existsSync(join(extensionsDir, folder, MANIFEST_FILE))) {
      problems.push({ path: folder, message: `has no ${MANIFEST_FILE}` });
    } else if (!listed.has(folder)) {
      problems.push({
        path: folder,
        message: `is not in ${CATALOGUE_FILE}: add { "id": "${folder}", "source": "./${folder}" }`,
      });
    }
  }
  for (const id of listed.keys()) {
    if (!existsSync(join(extensionsDir, id))) {
      problems.push({
        path: id,
        message: `is in ${CATALOGUE_FILE} but extensions/${id}/ is missing`,
      });
    }
  }
  return problems;
}

const CODEOWNERS_START =
  "# --- Marketplace plugins: generated by `pnpm marketplace:check --write-codeowners` ---";
const CODEOWNERS_END = "# --- End of marketplace plugins ---";

/** The CODEOWNERS lines of the catalogue's in-repo plugins: the owner, then their maintainers. */
export function codeownersBlock(catalogue) {
  const lines = [CODEOWNERS_START];
  for (const entry of catalogue?.plugins ?? []) {
    if (typeof entry?.source !== "string") continue;
    const owners = [OWNER, ...(entry.maintainers ?? []).filter((login) => login !== OWNER)];
    lines.push(`/extensions/${entry.id}/ ${owners.map((login) => `@${login}`).join(" ")}`);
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
