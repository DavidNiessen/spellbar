#!/usr/bin/env node
// Renames the product across the repository.
//
// The product name is still provisional, so every occurrence of it (display name, lowercase slug
// used for crates, packages, binaries and folders, upper-case slug used for environment
// variables, app identifier and repository path) is derived from `brand.json`. This script
// rewrites all tracked files and paths from the current values to new ones in one step.
//
// Usage:
//   node scripts/rename-brand.mjs --name Lumen [--slug lumen] [--identifier com.example.lumen]
//                                 [--repository owner/repo] [--dry-run]

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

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
 * Builds the ordered list of literal replacements from the current to the next brand.
 * Longer, more specific values come first so that, for example, the identifier is replaced
 * as a whole before its slug suffix would be.
 *
 * @param {{name: string, slug: string, identifier: string, repository: string}} from
 * @param {{name: string, slug: string, identifier: string, repository: string}} to
 * @returns {Array<[string, string]>}
 */
export function buildReplacements(from, to) {
  /** @type {Array<[string, string]>} */
  const pairs = [
    [from.repository, to.repository],
    [pagesPath(from.repository), pagesPath(to.repository)],
    [from.identifier, to.identifier],
    [from.name, to.name],
    [from.slug.toUpperCase().replaceAll("-", "_"), to.slug.toUpperCase().replaceAll("-", "_")],
    [from.slug.replaceAll("-", "_"), to.slug.replaceAll("-", "_")],
    [from.slug, to.slug],
  ];
  const seen = new Set();
  return pairs
    .filter(([a, b]) => a !== b && a.length > 0)
    .filter(([a]) => (seen.has(a) ? false : seen.add(a)))
    .sort((x, y) => y[0].length - x[0].length);
}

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
 * replaced again.
 *
 * @param {string} text
 * @param {Array<[string, string]>} replacements
 */
export function applyReplacements(text, replacements) {
  if (replacements.length === 0) return text;
  const pattern = new RegExp(replacements.map(([a]) => escapeRegExp(a)).join("|"), "g");
  const lookup = new Map(replacements);
  return text.replace(pattern, (match) => lookup.get(match) ?? match);
}

/** @param {string} value */
function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** @param {string} path */
function isBinary(path) {
  const dot = path.lastIndexOf(".");
  return dot !== -1 && BINARY_EXTENSIONS.has(path.slice(dot).toLowerCase());
}

/**
 * Validates a brand definition and returns it.
 * @param {{name?: string, slug?: string, identifier?: string, repository?: string}} brand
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
  return /** @type {{name: string, slug: string, identifier: string, repository: string}} */ (
    brand
  );
}

function main() {
  const { values } = parseArgs({
    options: {
      name: { type: "string" },
      slug: { type: "string" },
      identifier: { type: "string" },
      repository: { type: "string" },
      "dry-run": { type: "boolean", default: false },
    },
  });

  const root = execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
  const brandPath = join(root, "brand.json");
  const current = validateBrand(JSON.parse(readFileSync(brandPath, "utf8")));

  const name = values.name ?? current.name;
  const slug = values.slug ?? name.toLowerCase().replaceAll(/[^a-z0-9]+/g, "-");
  const identifier =
    values.identifier ?? current.identifier.replace(new RegExp(`${current.slug}$`), slug);
  const next = validateBrand({
    name,
    slug,
    identifier,
    repository: values.repository ?? current.repository,
  });

  const replacements = buildReplacements(current, next);
  if (replacements.length === 0) {
    console.warn("Nothing to rename.");
    return;
  }

  const files = execFileSync("git", ["ls-files", "-z"], { cwd: root, encoding: "utf8" })
    .split("\0")
    .filter(Boolean);

  let changedFiles = 0;
  let movedFiles = 0;
  for (const file of files) {
    const absolute = join(root, file);
    if (!existsSync(absolute)) continue;

    if (!isBinary(file)) {
      const before = readFileSync(absolute, "utf8");
      const after = applyReplacements(before, replacements);
      if (after !== before) {
        changedFiles += 1;
        if (!values["dry-run"]) writeFileSync(absolute, after);
      }
    }

    const target = applyReplacements(file, replacements);
    if (target !== file) {
      movedFiles += 1;
      console.warn(`move ${file} -> ${target}`);
      if (!values["dry-run"]) {
        mkdirSync(dirname(join(root, target)), { recursive: true });
        execFileSync("git", ["mv", file, target], { cwd: root });
      }
    }
  }

  console.warn(
    `${values["dry-run"] ? "Would update" : "Updated"} ${changedFiles} files and ${
      values["dry-run"] ? "would move" : "moved"
    } ${movedFiles} paths (${current.name} -> ${next.name}).`,
  );
  if (!values["dry-run"]) {
    console.warn("Next: run `pnpm install`, `cargo check --workspace`, and the test suites.");
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  main();
}
