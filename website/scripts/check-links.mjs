#!/usr/bin/env node
// Checks every internal link of the built site: each `href` and `src` in dist/ that stays on
// the site must name a page or file that exists, and a `#fragment` must name an element on
// that page. External links are not fetched. Exits with 1 and lists what is broken.
//
// Usage: node scripts/check-links.mjs [dist]

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { base, site, WEBSITE } from "../site.config.mjs";

const dist = process.argv[2] ?? join(WEBSITE, "dist");
const origin = new URL(site).origin;

/** Every file below `folder`. */
function files(folder) {
  return readdirSync(folder).flatMap((name) => {
    const path = join(folder, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

/** The site path of a file in dist/: `dist/docs/index.html` → `/spellbar/docs/`. */
function sitePath(file) {
  const path = `/${relative(dist, file).split("\\").join("/")}`.replace(/index\.html$/, "");
  return `${base}${path}`;
}

/** The file in dist/ a site path names, or null. */
function fileFor(path) {
  if (!path.startsWith(`${base}/`) && path !== base) return null;
  const inner = decodeURIComponent(path.slice(base.length)) || "/";
  const candidate = join(dist, inner);
  if (inner.endsWith("/")) {
    const index = join(candidate, "index.html");
    return existsSync(index) ? index : null;
  }
  if (existsSync(candidate) && statSync(candidate).isFile()) return candidate;
  return null;
}

const ids = new Map();
/** The `id`s (and `name`s of anchors) on a page. */
function idsOf(file) {
  let found = ids.get(file);
  if (!found) {
    const html = readFileSync(file, "utf8");
    found = new Set([...html.matchAll(/\s(?:id|name)="([^"]+)"/g)].map((match) => match[1]));
    ids.set(file, found);
  }
  return found;
}

const decode = (value) =>
  value
    .replace(/&amp;/g, "&")
    .replace(/&#x27;|&#39;/g, "'")
    .replace(/&quot;/g, '"');

const problems = [];
let checked = 0;
const pages = files(dist).filter((file) => file.endsWith(".html"));

for (const page of pages) {
  const html = readFileSync(page, "utf8")
    // Code and scripts are text, not links.
    .replace(/<script\b[\s\S]*?<\/script>/g, "")
    .replace(/<pre\b[\s\S]*?<\/pre>/g, "");
  const here = new URL(sitePath(page), origin);
  for (const tag of html.matchAll(/<(?:a|area|img|link|script|source|iframe)\b[^>]*>/g)) {
    // A canonical address names where the page is published, which may not be built here.
    if (/\srel="canonical"/.test(tag[0])) continue;
    const match = /\s(?:href|src)="([^"]*)"/.exec(tag[0]);
    if (!match) continue;
    const raw = decode(match[1]);
    if (!raw || /^(mailto:|tel:|javascript:|data:|spellbar:)/.test(raw)) continue;
    let url;
    try {
      url = new URL(raw, here);
    } catch {
      problems.push(`${sitePath(page)}: ${raw}: not a URL`);
      continue;
    }
    if (url.origin !== origin) continue;
    checked += 1;
    const target = url.pathname === here.pathname ? page : fileFor(url.pathname);
    if (!target) {
      problems.push(`${sitePath(page)}: ${raw}: no such page or file`);
      continue;
    }
    const fragment = decodeURIComponent(url.hash.slice(1));
    if (fragment && target.endsWith(".html") && !idsOf(target).has(fragment)) {
      problems.push(`${sitePath(page)}: ${raw}: no element with id "${fragment}"`);
    }
  }
}

if (problems.length > 0) {
  console.error(`✗ ${problems.length} broken links:\n  ${problems.join("\n  ")}`);
  process.exit(1);
}
process.stdout.write(`✓ ${checked} internal links on ${pages.length} pages\n`);
