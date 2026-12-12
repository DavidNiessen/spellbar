// Licences: a plugin of the official marketplace and everything it bundles must be under an
// open-source licence that may be distributed with this MIT-licensed repository.

import { existsSync, readFileSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

/**
 * Licences accepted for plugins and the packages they bundle: OSI-approved, and compatible
 * with shipping next to MIT code in one repository and one package. Strong copyleft (GPL,
 * AGPL) is not: a bundle mixing it with the SDK could not stay under the plugin's licence.
 */
export const ACCEPTED_LICENSES = new Set([
  "0BSD",
  "Apache-2.0",
  "BlueOak-1.0.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "CC0-1.0",
  "ISC",
  "MIT",
  "MIT-0",
  "MPL-2.0",
  "Python-2.0",
  "Unlicense",
  "Zlib",
]);

/**
 * Whether an SPDX expression is acceptable: every term of an `AND`, and at least one of an
 * `OR`, is an accepted licence. Parentheses group; `WITH` exceptions are not accepted.
 */
export function licenseAccepted(expression) {
  if (typeof expression !== "string" || expression.trim() === "") return false;
  const tokens = expression.match(/\(|\)|[^\s()]+/g) ?? [];
  let index = 0;
  const parseOr = () => {
    let value = parseAnd();
    while (tokens[index] === "OR") {
      index++;
      const right = parseAnd();
      value = value || right;
    }
    return value;
  };
  const parseAnd = () => {
    let value = parseAtom();
    while (tokens[index] === "AND") {
      index++;
      const right = parseAtom();
      value = value && right;
    }
    return value;
  };
  const parseAtom = () => {
    const token = tokens[index++];
    if (token === "(") {
      const value = parseOr();
      if (tokens[index++] !== ")") throw new Error("unbalanced parentheses");
      return value;
    }
    if (tokens[index] === "WITH") {
      index += 2;
      return false;
    }
    return ACCEPTED_LICENSES.has(token?.replace(/\+$/, "") ?? "");
  };
  try {
    const value = parseOr();
    return index === tokens.length && value;
  } catch {
    return false;
  }
}

function readJson(file) {
  return JSON.parse(readFileSync(file, "utf8"));
}

/** A package's licence as package.json states it (also the old `licenses` list). */
function packageLicense(pkg) {
  if (typeof pkg.license === "string") return pkg.license;
  if (pkg.license && typeof pkg.license.type === "string") return pkg.license.type;
  if (Array.isArray(pkg.licenses)) {
    return pkg.licenses.map((entry) => entry?.type ?? entry).join(" OR ");
  }
  return null;
}

/** The folder of package `name` as seen from `from`, or null. */
function resolvePackage(name, from) {
  const require = createRequire(join(from, "package.json"));
  for (const path of require.resolve.paths(name) ?? []) {
    const candidate = join(path, name, "package.json");
    if (existsSync(candidate)) return dirname(realpathSync(candidate));
  }
  return null;
}

/**
 * The licence problems of the plugin at `root`: its manifest's and package.json's licence,
 * a licence file where the licence is not the repository's own, and the licence of every
 * package it bundles (its `dependencies`, transitively; dev dependencies are not shipped).
 */
export function licenseProblems(
  root,
  manifest,
  { repositoryLicense = "MIT", external = false } = {},
) {
  const problems = [];
  const add = (file, message) =>
    problems.push({ severity: "error", file, rule: "license", message });
  const license = manifest?.license;
  if (!license) {
    add("spellbar.json", 'states no "license": plugins must be open source (MIT, Apache-2.0, …)');
  } else if (!licenseAccepted(license)) {
    add(
      "spellbar.json",
      `"${license}" is not accepted; use one of ${[...ACCEPTED_LICENSES].join(", ")}`,
    );
  }
  const pkgFile = join(root, "package.json");
  const pkg = existsSync(pkgFile) ? readJson(pkgFile) : null;
  if (pkg && license && packageLicense(pkg) !== license) {
    add(
      "package.json",
      `"license" is ${JSON.stringify(packageLicense(pkg))}; spellbar.json says "${license}"`,
    );
  }
  const hasFile = ["LICENSE", "LICENSE.md", "LICENSE.txt"].some((name) =>
    existsSync(join(root, name)),
  );
  if (!hasFile && (external || (license && license !== repositoryLicense))) {
    add(
      "LICENSE",
      external
        ? "missing: an external plugin carries its licence text"
        : `missing: the plugin's licence (${license}) differs from the repository's, so it needs its own text`,
    );
  }
  if (!pkg) return problems;
  const seen = new Set();
  const visit = (name, from, via) => {
    const folder = resolvePackage(name, from);
    if (!folder) {
      add("package.json", `${via.join(" › ")} is not installed; run pnpm install`);
      return;
    }
    if (seen.has(folder)) return;
    seen.add(folder);
    const dependency = readJson(join(folder, "package.json"));
    const found = packageLicense(dependency);
    if (!licenseAccepted(found)) {
      add(
        "package.json",
        `bundles ${via.join(" › ")}@${dependency.version}, licensed ${found ?? "without a licence"}, which is not accepted`,
      );
    }
    for (const next of Object.keys(dependency.dependencies ?? {})) {
      visit(next, folder, [...via, next]);
    }
  };
  for (const name of Object.keys(pkg.dependencies ?? {})) {
    // The app provides these at run time; they are never bundled.
    if (["@spellbar/api", "react"].includes(name)) continue;
    visit(name, root, [name]);
  }
  return problems;
}
