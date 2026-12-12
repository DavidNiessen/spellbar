#!/usr/bin/env node
// Renames the product across the repository.
//
// Every occurrence of the product's name is derived from `brand.json`: the display name, the
// lowercase slug (crates, npm packages and their scope, binaries, the command line, the
// plugin CLI, the manifest and package file names, the deep link scheme, folders), the
// upper-case slug (environment variables), the snake-case slug (Rust paths), the app
// identifier (app folders, the credential store service) and the repository path (links,
// GitHub Pages URLs). This script rewrites tracked files and paths from the current values to
// new ones in one step, moves renamed folders as a whole, records the old brand under
// `previous` in `brand.json` and regenerates the Rust brand module, which the app reads to
// carry over what an earlier name left on a computer.
//
// Running it again with the same values changes nothing, so it is safe to repeat.
//
// Usage:
//   node scripts/rename-brand.mjs --name Lumen [--slug lumen] [--identifier com.example.lumen]
//                                 [--repository owner/repo] [--dry-run]
//   node scripts/rename-brand.mjs --check    fails when generated files are out of date

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const BRAND_FILE = "brand.json";
/** The app's Tauri configuration, which registers the link schemes. */
const TAURI_CONFIG = "apps/desktop/src-tauri/tauri.conf.json";

const BINARY_EXTENSIONS = new Set([
  ".png",
  ".ico",
  ".icns",
  ".jpg",
  ".jpeg",
  ".gif",
  ".webp",
  ".woff",
  ".woff2",
  ".ttf",
  ".gguf",
  ".zip",
  ".gz",
  ".pdf",
]);

/**
 * @typedef {{name: string, slug: string, identifier: string, repository: string}} Brand
 * @typedef {Brand & {linkAlias?: boolean}} PreviousBrand An earlier name; with `linkAlias`, the
 *   app still answers to its link scheme (keep it for one release after a rename).
 * @typedef {Brand & {previous?: PreviousBrand[]}} BrandFile
 */

/**
 * The Rust module generated from `brand.json`, relative to the repository root.
 * @param {Brand} brand
 */
export function brandModulePath(brand) {
  return `crates/${brand.slug}-core/src/brand.rs`;
}

/**
 * A literal replacement: the text, what replaces it, and what replaces it inside an
 * identifier (next to a letter, digit or underscore, as in `oldname_core` or `OldnameView`),
 * where a multi-word name cannot keep its dashes or spaces.
 *
 * @typedef {[string, string] | [string, string, string]} Replacement
 */

/**
 * Builds the ordered list of literal replacements from the current to the next brand.
 * Longer, more specific values come first so that, for example, the identifier is replaced
 * as a whole before its slug suffix would be.
 *
 * @param {Brand} from
 * @param {Brand} to
 * @returns {Replacement[]}
 */
export function buildReplacements(from, to) {
  /** @type {Replacement[]} */
  const pairs = [
    [from.repository, to.repository],
    [pagesPath(from.repository), pagesPath(to.repository)],
    [from.identifier, to.identifier],
    [from.name, to.name, to.name.replaceAll(" ", "")],
    [upperSlug(from.slug), upperSlug(to.slug)],
    // Before the snake-case slug, which is the same text when the slug has no dash.
    [from.slug, to.slug, snakeSlug(to.slug)],
    [snakeSlug(from.slug), snakeSlug(to.slug)],
  ];
  const seen = new Set();
  return pairs
    .filter(([a, b]) => a !== b && a.length > 0)
    .filter(([a]) => (seen.has(a) ? false : seen.add(a)))
    .sort((x, y) => y[0].length - x[0].length);
}

/** @param {string} slug */
const upperSlug = (slug) => slug.toUpperCase().replaceAll("-", "_");
/** @param {string} slug */
const snakeSlug = (slug) => slug.replaceAll("-", "_");

/**
 * GitHub Pages host and path for a repository, e.g. `owner.github.io/repo`.
 * @param {string} repository `owner/repo`
 */
function pagesPath(repository) {
  const [owner, repo] = repository.split("/");
  return `${owner?.toLowerCase()}.github.io/${repo}`;
}

/**
 * Applies replacements to a string in a single pass, so a replacement's output is never
 * replaced again. Columns stay aligned: when a name changes length, the next run of two or
 * more spaces on its line (padding before an aligned comment or table cell) takes up the
 * difference, keeping at least two spaces.
 *
 * @param {string} text
 * @param {Replacement[]} replacements
 */
export function applyReplacements(text, replacements) {
  if (replacements.length === 0) return text;
  const names = replacements.map(([a]) => escapeRegExp(a)).join("|");
  const pattern = new RegExp(`${names}|( {2,})|(\\n)`, "g");
  const lookup = new Map(replacements.map((replacement) => [replacement[0], replacement]));
  // How much longer the line has become since its last padding.
  let drift = 0;
  return text.replace(
    pattern,
    (
      match,
      /** @type {string | undefined} */ padding,
      /** @type {string | undefined} */ newline,
      /** @type {number} */ offset,
    ) => {
      if (newline !== undefined) {
        drift = 0;
        return match;
      }
      if (padding !== undefined) {
        if (drift === 0) return match;
        const width = Math.max(2, padding.length - drift);
        drift -= padding.length - width;
        return " ".repeat(width);
      }
      const replacement = lookup.get(match);
      if (!replacement) return match;
      const [, plain, identifier] = replacement;
      const before = text[offset - 1] ?? "";
      const after = text[offset + match.length] ?? "";
      const inIdentifier = /\w/.test(before) || /\w/.test(after);
      const output = inIdentifier && identifier !== undefined ? identifier : plain;
      drift += output.length - match.length;
      return output;
    },
  );
}

/** @param {string} value */
function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Whether a file is binary: by extension, or because it has a NUL byte.
 * @param {string} path
 * @param {Buffer} bytes
 */
function isBinary(path, bytes) {
  const dot = path.lastIndexOf(".");
  if (dot !== -1 && BINARY_EXTENSIONS.has(path.slice(dot).toLowerCase())) return true;
  return bytes.includes(0);
}

/**
 * The first rename a list of paths needs, or `null`: the shallowest path segment that
 * changes, so a folder moves as a whole (with untracked files in it) before its files would.
 *
 * @param {string[]} paths repository-relative, `/`-separated
 * @param {Replacement[]} replacements
 * @returns {{from: string, to: string} | null}
 */
export function nextMove(paths, replacements) {
  /** @type {{from: string, to: string, depth: number} | null} */
  let best = null;
  for (const path of paths) {
    const segments = path.split("/");
    for (let depth = 0; depth < segments.length; depth += 1) {
      if (best && depth >= best.depth) break;
      const segment = /** @type {string} */ (segments[depth]);
      const renamed = applyReplacements(segment, replacements);
      if (renamed !== segment) {
        const parent = segments.slice(0, depth);
        best = {
          from: [...parent, segment].join("/"),
          to: [...parent, renamed].join("/"),
          depth,
        };
        break;
      }
    }
  }
  return best && { from: best.from, to: best.to };
}

/**
 * Validates a brand definition and returns it.
 * @param {{name?: string, slug?: string, identifier?: string, repository?: string}} brand
 * @returns {Brand}
 */
export function validateBrand(brand) {
  const errors = [];
  if (!brand.name || !/^[A-Z][A-Za-z0-9 ]{1,30}$/.test(brand.name)) {
    errors.push("name must start with a capital letter and use letters, digits and spaces");
  }
  if (!brand.slug || !/^[a-z][a-z0-9-]{1,30}$/.test(brand.slug)) {
    errors.push("slug must be lowercase letters, digits and dashes");
  }
  if (!brand.identifier || !/^[a-z][a-z0-9-]*(\.[a-z0-9-]+)+$/.test(brand.identifier)) {
    errors.push("identifier must be reverse-DNS, e.g. com.example.app");
  }
  if (!brand.repository || !/^[\w.-]+\/[\w.-]+$/.test(brand.repository)) {
    errors.push("repository must be owner/name");
  }
  if (errors.length > 0) throw new Error(`Invalid brand: ${errors.join("; ")}`);
  return {
    name: /** @type {string} */ (brand.name),
    slug: /** @type {string} */ (brand.slug),
    identifier: /** @type {string} */ (brand.identifier),
    repository: /** @type {string} */ (brand.repository),
  };
}

/**
 * The brand file after renaming `current` to `next`: the old brand goes first in `previous`,
 * with its link scheme kept as an alias, and the new one leaves it, should the product take
 * back an earlier name.
 *
 * @param {BrandFile} current
 * @param {Brand} next
 * @returns {BrandFile & {$comment?: string}}
 */
export function nextBrandFile(current, next) {
  const { previous = [], ...rest } = current;
  const old = validateBrand(rest);
  const differs = buildReplacements(old, next).length > 0;
  /** @type {PreviousBrand[]} */
  const history = (differs ? [{ ...old, linkAlias: true }, ...previous] : previous)
    .map((brand) => ({ ...validateBrand(brand), linkAlias: brand.linkAlias === true }))
    .filter((brand) => brand.slug !== next.slug && brand.identifier !== next.identifier)
    .filter((brand, index, all) => all.findIndex((other) => other.slug === brand.slug) === index);
  return {
    $comment:
      "Single source of truth for the product's name and identifiers. Change it only with `pnpm rename-brand` so every file stays in sync. `previous` lists earlier names, newest first; the app carries over what they left on a computer, and answers to the link scheme of those with `linkAlias`.",
    ...next,
    previous: history,
  };
}

/**
 * The link schemes the app registers: its own, then those of earlier names with `linkAlias`.
 * @param {BrandFile} file
 */
export function linkSchemes(file) {
  return [
    file.slug,
    ...(file.previous ?? []).filter((brand) => brand.linkAlias).map((brand) => brand.slug),
  ];
}

/**
 * The Tauri configuration with `schemes` set.
 * @param {string} text
 * @param {string[]} schemes
 */
export function withSchemes(text, schemes) {
  return text.replace(
    /"schemes":\s*\[[^\]]*\]/,
    `"schemes": [${schemes.map((scheme) => JSON.stringify(scheme)).join(", ")}]`,
  );
}

/**
 * The Rust module with the brand's names, formatted as rustfmt would.
 * @param {BrandFile} file
 */
export function brandModule(file) {
  const current = validateBrand(file);
  const previous = (file.previous ?? []).map((brand) => validateBrand(brand));
  /** @param {Brand} brand @param {string} indent */
  const fields = (brand, indent) =>
    [
      `${indent}name: ${JSON.stringify(brand.name)},`,
      `${indent}slug: ${JSON.stringify(brand.slug)},`,
      `${indent}identifier: ${JSON.stringify(brand.identifier)},`,
    ].join("\n");
  const aliases = linkSchemes(file).slice(1);
  let list;
  if (previous.length === 0) {
    list = "pub const PREVIOUS: &[Brand] = &[];";
  } else if (previous.length === 1) {
    list = `pub const PREVIOUS: &[Brand] = &[Brand {\n${fields(/** @type {Brand} */ (previous[0]), "    ")}\n}];`;
  } else {
    const entries = previous.map((brand) => `    Brand {\n${fields(brand, "        ")}\n    },`);
    list = `pub const PREVIOUS: &[Brand] = &[\n${entries.join("\n")}\n];`;
  }
  return `// @generated by \`pnpm rename-brand\` from \`brand.json\`. Do not edit.

//! The product's names: the current one and the ones it had before.
//!
//! The app reads [\`PREVIOUS\`] to carry over what an earlier name left on a computer: its
//! folders, its entries in the credential store, its links.

/// A name of the product.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brand {
    /// The display name.
    pub name: &'static str,
    /// The lowercase name of crates, binaries, the command line and the link scheme.
    pub slug: &'static str,
    /// The app identifier, which names the app's folders and its credential store service.
    pub identifier: &'static str,
}

/// The product's name now.
pub const CURRENT: Brand = Brand {
${fields(current, "    ")}
};

/// Earlier names, newest first.
${list}

/// The link schemes of earlier names the app still answers to (\`linkAlias\` in
/// \`brand.json\`). Links it hands out always use [\`CURRENT\`]'s.
pub const LINK_ALIASES: &[&str] = &[${aliases.map((alias) => JSON.stringify(alias)).join(", ")}];
`;
}

/**
 * The files generated from the brand file, as they should read, by path. Each takes the
 * file's current text, or `null` when it is missing.
 *
 * @param {BrandFile} file
 * @returns {Map<string, (text: string | null) => string | null>}
 */
function generatedFiles(file) {
  return new Map([
    [brandModulePath(file), () => brandModule(file)],
    [TAURI_CONFIG, (text) => text && withSchemes(text, linkSchemes(file))],
  ]);
}

/**
 * Brings the generated files in line with the brand file. Returns the paths that were (or,
 * with `write` false, would be) changed.
 *
 * @param {string} root @param {BrandFile} file @param {boolean} write
 */
export function syncGenerated(root, file, write) {
  const stale = [];
  for (const [path, generate] of generatedFiles(file)) {
    const absolute = join(root, path);
    const before = existsSync(absolute) ? readFileSync(absolute, "utf8") : null;
    const after = generate(before);
    if (after === null || after === before) continue;
    stale.push(path);
    if (write) writeFileSync(absolute, after);
  }
  return stale;
}

/** @param {string} root @param {string[]} args */
function git(root, args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8" });
}

/** @param {string} root */
function trackedFiles(root) {
  return git(root, ["ls-files", "-z"]).split("\0").filter(Boolean);
}

/**
 * Removes now-empty folders up from `dir`, stopping at the root.
 * @param {string} root @param {string} dir
 */
function pruneEmpty(root, dir) {
  let current = dir;
  while (current && current !== ".") {
    try {
      rmdirSync(join(root, current));
    } catch {
      return;
    }
    current = current.split("/").slice(0, -1).join("/");
  }
}

/**
 * Files that still mention a brand, case-insensitively, with the number of mentions, leaving
 * out the brand file and module, which keep earlier names on purpose.
 * @param {string} root @param {Brand} brand @param {string[]} skip
 */
function mentions(root, brand, skip) {
  const needles = [brand.slug, snakeSlug(brand.slug), brand.name].map((n) => n.toLowerCase());
  /** @type {Array<[string, number]>} */
  const found = [];
  for (const file of trackedFiles(root)) {
    if (skip.includes(file)) continue;
    const absolute = join(root, file);
    if (!existsSync(absolute)) continue;
    const bytes = readFileSync(absolute);
    const text = (
      isBinary(file, bytes) ? file : `${file}\n${bytes.toString("utf8")}`
    ).toLowerCase();
    let count = 0;
    for (const needle of new Set(needles)) count += text.split(needle).length - 1;
    if (count > 0) found.push([file, count]);
  }
  return found;
}

function main() {
  const { values } = parseArgs({
    options: {
      name: { type: "string" },
      slug: { type: "string" },
      identifier: { type: "string" },
      repository: { type: "string" },
      "dry-run": { type: "boolean", default: false },
      check: { type: "boolean", default: false },
    },
  });
  const dryRun = values["dry-run"];

  const root = git(process.cwd(), ["rev-parse", "--show-toplevel"]).trim();
  const brandPath = join(root, BRAND_FILE);
  /** @type {BrandFile} */
  const file = JSON.parse(readFileSync(brandPath, "utf8"));
  const current = validateBrand(file);

  if (values.check) {
    for (const path of syncGenerated(root, file, false)) {
      console.error(`${path} is out of date; run \`pnpm rename-brand\` to regenerate it.`);
      process.exitCode = 1;
    }
    return;
  }

  const name = values.name ?? current.name;
  const slug =
    values.slug ?? (values.name ? name.toLowerCase().replaceAll(/[^a-z0-9]+/g, "-") : current.slug);
  const identifier =
    values.identifier ?? current.identifier.replace(new RegExp(`${current.slug}$`), slug);
  const next = validateBrand({
    name,
    slug,
    identifier,
    repository: values.repository ?? current.repository,
  });

  const replacements = buildReplacements(current, next);
  const nextFile = nextBrandFile(file, next);
  const generated = brandModulePath(current);

  let changedFiles = 0;
  for (const path of trackedFiles(root)) {
    if (path === BRAND_FILE || path === generated) continue;
    const absolute = join(root, path);
    if (!existsSync(absolute)) continue;
    const bytes = readFileSync(absolute);
    if (isBinary(path, bytes)) continue;
    const before = bytes.toString("utf8");
    const after = applyReplacements(before, replacements);
    if (after !== before) {
      changedFiles += 1;
      if (!dryRun) writeFileSync(absolute, after);
    }
  }

  let moves = 0;
  if (dryRun) {
    for (const path of trackedFiles(root)) {
      const target = path
        .split("/")
        .map((segment) => applyReplacements(segment, replacements))
        .join("/");
      if (target !== path) {
        moves += 1;
        console.warn(`would move ${path} -> ${target}`);
      }
    }
  } else {
    for (let move = nextMove(trackedFiles(root), replacements); move; ) {
      if (existsSync(join(root, move.to))) {
        throw new Error(`cannot move ${move.from}: ${move.to} exists`);
      }
      console.warn(`move ${move.from} -> ${move.to}`);
      git(root, ["mv", move.from, move.to]);
      pruneEmpty(root, move.from.split("/").slice(0, -1).join("/"));
      moves += 1;
      move = nextMove(trackedFiles(root), replacements);
    }
  }

  const brandText = `${JSON.stringify(nextFile, null, 2)}\n`;
  const brandStale = readFileSync(brandPath, "utf8") !== brandText;
  if (!dryRun && brandStale) writeFileSync(brandPath, brandText);
  const regenerated = syncGenerated(root, nextFile, !dryRun);
  const modulePath = brandModulePath(next);
  if (!dryRun && regenerated.includes(modulePath)) git(root, ["add", "--", modulePath]);

  if (replacements.length === 0) {
    console.warn(
      regenerated.length > 0 || brandStale
        ? `${dryRun ? "Would regenerate" : "Regenerated"} ${[
            ...(brandStale ? [BRAND_FILE] : []),
            ...regenerated,
          ].join(", ")}; nothing to rename.`
        : "Nothing to rename.",
    );
    return;
  }
  console.warn(
    `${dryRun ? "Would update" : "Updated"} ${changedFiles} files and ${
      dryRun ? "would move" : "moved"
    } ${moves} paths (${current.name} -> ${next.name}).`,
  );
  if (!dryRun) {
    const left = mentions(root, current, [BRAND_FILE, modulePath]);
    if (left.length > 0) {
      console.warn(
        `\nStill mentioning ${current.name} in another spelling (check by hand):\n${left
          .map(([path, count]) => `  ${path} (${count})`)
          .join("\n")}`,
      );
    }
    console.warn(
      [
        "",
        "Next:",
        "  pnpm install                      (lockfile)",
        "  cargo update --workspace           (Cargo.lock)",
        "  cargo fmt --all && pnpm lint:fix   (import order and line lengths)",
        `  ${upperSlug(next.slug)}_UPDATE_BINDINGS=1 cargo test -p ${next.slug}-desktop   (IPC bindings)`,
        "  pnpm -r --filter ./packages/* test -- -u   (snapshots), then every test suite",
      ].join("\n"),
    );
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  main();
}
