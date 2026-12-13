#!/usr/bin/env node
// Prepares what the site is built from, before `astro build`:
//
// - docs:      the Markdown pages of `docs.config.mjs` → src/content/docs/
// - api:       the API reference, generated from `@spellbar/api` with TypeDoc → src/content/docs/docs/api/
// - assets:    schemas/*.json → public/schemas/ (the URLs the schemas' `$id`s name), the favicon
// - catalogue: the official marketplace's catalogue, built from source with
//              `spellbar-plugin marketplace build` → public/extensions/ (where the app reads
//              it); the marketplace pages are generated from it
// - demo:      the app's bar, built for the browser with its in-memory backend → public/demo/
//
// Everything written here is generated and ignored by git. Usage:
//   node scripts/prepare.mjs [--only docs,catalogue] [--skip demo,api]

import { execFileSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, posix, relative } from "node:path";
import { parseArgs } from "node:util";
import { apiReference, pages } from "../docs.config.mjs";
import { github, href, pagesUrl, ROOT, WEBSITE } from "../site.config.mjs";
import { frontMatter, resolveRepoLink, rewriteLinks, splitPage } from "./markdown.mjs";

const CONTENT = join(WEBSITE, "src/content/docs");
const GENERATED = join(WEBSITE, ".generated");
const PUBLIC = join(WEBSITE, "public");
const IMAGE = /\.(png|jpe?g|gif|svg|webp)$/i;

const STEPS = { docs, assets, catalogue, demo };

function main() {
  const { values } = parseArgs({
    options: { only: { type: "string" }, skip: { type: "string" } },
  });
  const only = values.only?.split(",");
  const skip = values.skip?.split(",") ?? [];
  for (const [name, step] of Object.entries(STEPS)) {
    if ((only && !only.includes(name)) || skip.includes(name)) continue;
    const started = Date.now();
    step({ api: !skip.includes("api") });
    process.stdout.write(`✓ ${name} (${Date.now() - started} ms)\n`);
  }
}

/** Pages of the repository and the generated API reference → src/content/docs/. */
function docs({ api }) {
  rmSync(CONTENT, { recursive: true, force: true });
  /** @type {{ source: string, slug: string, file: string, generated?: boolean }[]} */
  const all = pages.map((page) => ({ ...page, file: join(ROOT, page.source) }));
  if (api) all.push(...apiPages());
  const slugOf = new Map(all.map((page) => [page.source, page.slug]));
  // The SDK's entry point stands for its reference: on GitHub such a link opens the source.
  if (api) {
    slugOf.set("packages/api/src/index.ts", apiReference.slug);
    slugOf.set("packages/api", apiReference.slug);
  }
  const problems = [];

  for (const page of all) {
    const text = readFileSync(page.file, "utf8");
    const { title, description, body } = splitPage(text);
    const rewritten = rewriteLinks(body, (target) => {
      if (target.startsWith(pagesUrl)) return href(target.slice(pagesUrl.length));
      const link = resolveRepoLink(page.source, target);
      if (!link) return target;
      const slug = slugOf.get(link.path) ?? slugOf.get(`${link.path}/README.md`);
      if (slug !== undefined) return `${href(slug)}/${link.hash}`;
      const file = join(ROOT, link.path);
      if (!existsSync(file)) {
        problems.push(`${page.source}: ${target}: no such file`);
        return target;
      }
      if (IMAGE.test(link.path)) {
        const copy = join(PUBLIC, "_repo", link.path);
        mkdirSync(dirname(copy), { recursive: true });
        cpSync(file, copy);
        return href(`_repo/${link.path}`);
      }
      return statSync(file).isDirectory()
        ? github.tree(link.path)
        : `${github.blob(link.path)}${link.hash}`;
    });
    const out = join(CONTENT, page.slug, "index.md");
    mkdirSync(dirname(out), { recursive: true });
    writeFileSync(
      out,
      frontMatter({
        title,
        description,
        editUrl: page.generated ? false : github.blob(page.source).replace("/blob/", "/edit/"),
      }) + rewritten,
    );
  }
  if (problems.length > 0) {
    throw new Error(`broken links in the documentation:\n  ${problems.join("\n  ")}`);
  }
}

/**
 * Generates the API reference with TypeDoc and lists its pages; also writes the sidebar
 * group for it to .generated/api-sidebar.json, which the Astro config reads.
 */
function apiPages() {
  const out = join(GENERATED, "api");
  rmSync(out, { recursive: true, force: true });
  execFileSync(
    process.execPath,
    [
      join(WEBSITE, "node_modules/typedoc/bin/typedoc"),
      "--options",
      join(WEBSITE, "typedoc.json"),
      "--out",
      out,
      "--sourceLinkTemplate",
      `${github.repo}/blob/{gitRevision}/{path}#L{line}`,
    ],
    { cwd: WEBSITE, stdio: ["ignore", "inherit", "inherit"] },
  );

  // The overview page: a title and an introduction above TypeDoc's index.
  const index = join(out, "index.md");
  writeFileSync(
    index,
    readFileSync(index, "utf8").replace(
      /^# .*$/m,
      [
        "# API reference",
        "",
        "Everything `@spellbar/api` exports, generated from its TypeScript sources. Start with the",
        "[plugin guide](../../../docs/guide/plugins/README.md) for how the pieces fit together; each",
        "entry links to its source on GitHub.",
      ].join("\n"),
    ),
  );

  const found = [];
  const walk = (folder) => {
    for (const name of readdirSync(folder).sort()) {
      const path = join(folder, name);
      if (statSync(path).isDirectory()) walk(path);
      else if (name.endsWith(".md")) found.push(path);
    }
  };
  walk(out);

  const groups = new Map();
  const result = found.map((file) => {
    const rel = relative(out, file).split("\\").join("/");
    const name = rel.replace(/\.md$/, "");
    const slug =
      name === "index" ? apiReference.slug : `${apiReference.slug}/${name.toLowerCase()}`;
    const folder = posix.dirname(rel);
    if (folder !== ".") {
      const list = groups.get(folder) ?? [];
      list.push({ label: posix.basename(name), link: `/${slug}/` });
      groups.set(folder, list);
    }
    return {
      source: relative(ROOT, file).split("\\").join("/"),
      slug,
      file,
      generated: true,
    };
  });

  const labels = {
    variables: "Components and objects",
    functions: "Functions and hooks",
    classes: "Classes",
    interfaces: "Interfaces",
    "type-aliases": "Types",
  };
  const order = Object.keys(labels);
  const sidebar = {
    label: apiReference.label,
    items: [
      { label: "Overview", link: `/${apiReference.slug}/` },
      ...[...groups.entries()]
        .sort(([a], [b]) => order.indexOf(a) - order.indexOf(b))
        .map(([folder, items]) => ({ label: labels[folder] ?? folder, collapsed: true, items })),
    ],
  };
  writeFileSync(join(GENERATED, "api-sidebar.json"), `${JSON.stringify(sidebar, null, 2)}\n`);
  return result;
}

/**
 * The JSON Schemas, served at the URLs their `$id`s and the manifests' `$schema`s name, and
 * the logo as the favicon.
 */
function assets() {
  const out = join(PUBLIC, "schemas");
  rmSync(out, { recursive: true, force: true });
  cpSync(join(ROOT, "schemas"), out, { recursive: true });
  cpSync(join(ROOT, "assets/brand/logo.svg"), join(PUBLIC, "favicon.svg"));
}

/**
 * The official marketplace's catalogue, built from source like the app expects it at
 * `<site>/extensions/index.json`. Signed when `SPELLBAR_MARKETPLACE_KEY` holds the key (in
 * CI); `MARKETPLACE_BUILDER` names the CI run in each package's attestation.
 */
function catalogue() {
  const out = join(PUBLIC, "extensions");
  rmSync(out, { recursive: true, force: true });
  const args = [
    join(ROOT, "packages/cli/bin/spellbar-plugin.js"),
    "marketplace",
    "build",
    ROOT,
    "--out",
    out,
    "--repository",
    `${github.repo}.git`,
  ];
  if (process.env.MARKETPLACE_BUILDER) args.push("--builder", process.env.MARKETPLACE_BUILDER);
  // Reproducible output for the same commit: the commit's time, not the clock's.
  const generated = execFileSync("git", ["log", "-1", "--format=%cI"], {
    cwd: ROOT,
    encoding: "utf8",
  }).trim();
  if (generated)
    args.push("--generated", new Date(generated).toISOString().replace(/\.\d+Z$/, "Z"));
  execFileSync(process.execPath, args, { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
  if (!existsSync(join(out, "index.json"))) throw new Error("the catalogue was not written");
}

/** The bar, built from the app's sources for the browser, with the in-memory backend. */
function demo() {
  const out = join(PUBLIC, "demo");
  rmSync(out, { recursive: true, force: true });
  execFileSync(
    "pnpm",
    [
      "--dir",
      join(ROOT, "apps/desktop"),
      "exec",
      "vite",
      "build",
      "--config",
      "vite.demo.config.ts",
      "--outDir",
      out,
      "--emptyOutDir",
      "--logLevel",
      "warn",
    ],
    { cwd: ROOT, stdio: ["ignore", "inherit", "inherit"] },
  );
}

main();
