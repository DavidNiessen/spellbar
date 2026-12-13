// The site's name, links and paths for pages and components.
import { brand, github } from "../../site.config.mjs";

export { brand, github };

/** The site's base path without a trailing slash: `/spellbar`, or `""` at a domain's root. */
export const base = import.meta.env.BASE_URL.replace(/\/$/, "");

/** A path inside the site, with the base: `url("docs/")` → `/spellbar/docs/`. */
export function url(path = ""): string {
  return `${base}/${path.replace(/^\/+/, "")}`;
}
