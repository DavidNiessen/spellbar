// Where the site is served and what it is called, for the Astro config and the build scripts.
//
// The product's name and repository come from `brand.json`, so `pnpm rename-brand` renames
// the site too. The site's address defaults to the repository's GitHub Pages URL
// (`https://<owner>.github.io/<repo>/`); set `SITE_URL` and `BASE_PATH` to serve it elsewhere,
// for example `SITE_URL=https://example.org BASE_PATH=/` for a custom domain. The Pages
// workflow passes the values GitHub reports, so a custom domain set in the repository's
// settings needs no change here.

import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import brandFile from "../brand.json" with { type: "json" };

/** The website package's folder. */
export const WEBSITE = dirname(fileURLToPath(import.meta.url));
/** The repository's root. */
export const ROOT = join(WEBSITE, "..");

/** The product's name and identifiers, from `brand.json`. */
export const brand = {
  name: brandFile.name,
  slug: brandFile.slug,
  repository: brandFile.repository,
};

const [owner = "", repo = ""] = brand.repository.split("/");

/** `/repo` style, without a trailing slash; empty at the root of a domain. */
export function normaliseBase(value) {
  const trimmed = (value ?? "").trim().replace(/^\/+|\/+$/g, "");
  return trimmed ? `/${trimmed}` : "";
}

/**
 * The site's address on GitHub Pages. Pages of the repository link to the site with it, so
 * the links work on GitHub; the build turns them into links within the site.
 */
export const pagesUrl = `https://${owner.toLowerCase()}.github.io/${repo}/`;

/** The origin the site is served from, without a trailing slash. */
export const site = (process.env.SITE_URL || `https://${owner.toLowerCase()}.github.io`).replace(
  /\/+$/,
  "",
);
/** The path the site is served under: `/spellbar`, or `""` at the root of a domain. */
export const base = normaliseBase(process.env.BASE_PATH ?? `/${repo}`);

/** A path inside the site, with the base: `href("/docs/")` → `/spellbar/docs/`. */
export function href(path) {
  return `${base}/${path.replace(/^\/+/, "")}`;
}

/** Links to the repository on GitHub. */
export const github = {
  repo: `https://github.com/${brand.repository}`,
  releases: `https://github.com/${brand.repository}/releases`,
  latest: `https://github.com/${brand.repository}/releases/latest`,
  issues: `https://github.com/${brand.repository}/issues`,
  /** A file or folder of the default branch. */
  blob: (path) => `https://github.com/${brand.repository}/blob/master/${path}`,
  tree: (path) => `https://github.com/${brand.repository}/tree/master/${path}`,
};
