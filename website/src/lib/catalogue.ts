// The official marketplace's catalogue for the marketplace pages: the `index.json` that
// `scripts/prepare.mjs` builds into public/extensions/ with `spellbar-plugin marketplace
// build`, the same file the app reads. Pages are generated from it at build time, so they show
// exactly what the store offers.

import { createMarkdownProcessor } from "@astrojs/markdown-remark";
import marketplaceFile from "../../../spellbar-marketplace.json";
import catalogueFile from "../../public/extensions/index.json";
import { withoutGeneratedSections } from "../../scripts/markdown.mjs";
import { github } from "../../site.config.mjs";
import { url } from "./site";

export interface Command {
  name: string;
  title: string;
  mode: "view" | "no-view" | "background" | "tray";
  description?: string;
}

export interface Source {
  type: "path" | "github" | "git" | "bundle";
  path?: string;
  repo?: string;
  url?: string;
  ref?: string;
  commit?: string;
}

export interface Plugin {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  license?: string;
  categories?: string[];
  platforms?: string[];
  engine?: string;
  capabilities?: Record<string, unknown>;
  commands?: Command[];
  widgets?: { name: string; title: string }[];
  source: Source;
  icon?: string;
  readme?: string;
  screenshots?: string[];
  package: { url: string; sha256: string; size: number };
}

export interface Theme {
  id: string;
  name: string;
  version: string;
  description?: string;
  author: string;
  license?: string;
  appearances: ("light" | "dark")[];
  /** Per appearance: panel, text, accent and selection. */
  swatches: [string, string, string, string][];
  file: { url: string; sha256: string; size: number };
  readme?: string;
  screenshots?: string[];
  source: Source;
}

interface Catalogue {
  marketplace: { name: string; title: string; description?: string; commit?: string };
  generated: string;
  plugins: Plugin[];
  themes?: Theme[];
}

export const catalogue = catalogueFile as unknown as Catalogue;
export const plugins = [...catalogue.plugins].sort((a, b) => a.name.localeCompare(b.name));
export const themes = [...(catalogue.themes ?? [])].sort((a, b) => a.name.localeCompare(b.name));

/** A file of the catalogue (`assets/…`, `packages/…`), as a URL of the site. */
export function asset(path: string): string {
  return url(`extensions/${path}`);
}

/** The link that opens a plugin's or theme's page in the app's store. */
export function storeLink(id: string): string {
  return `spellbar://store/${catalogue.marketplace.name}/${id}`;
}

export const pluginPage = (id: string) => url(`marketplace/plugins/${id}/`);
export const themePage = (id: string) => url(`marketplace/themes/${id}/`);

/** Where an entry's source can be read. */
export function sourceUrl(source: Source): string | undefined {
  switch (source.type) {
    case "path":
      return source.path ? github.tree(source.path) : undefined;
    case "github":
      return `https://github.com/${source.repo}/tree/${source.commit ?? source.ref ?? ""}`;
    case "git":
      return source.url;
    default:
      return undefined;
  }
}

/** Category IDs of the manifest schema, as people read them. */
export const CATEGORY_LABELS: Record<string, string> = {
  applications: "Applications",
  communication: "Communication",
  data: "Data",
  "design-tools": "Design Tools",
  "developer-tools": "Developer Tools",
  documentation: "Documentation",
  finance: "Finance",
  fun: "Fun",
  media: "Media",
  news: "News",
  productivity: "Productivity",
  security: "Security",
  system: "System",
  web: "Web",
  other: "Other",
};

export const categoryLabel = (id: string) => CATEGORY_LABELS[id] ?? id;

/** The categories that have plugins, most used first. */
export function categories(): { id: string; label: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const plugin of plugins) {
    for (const category of plugin.categories ?? []) {
      counts.set(category, (counts.get(category) ?? 0) + 1);
    }
  }
  return [...counts.entries()]
    .map(([id, count]) => ({ id, label: categoryLabel(id), count }))
    .sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
}

export const MODE_LABELS: Record<Command["mode"], string> = {
  view: "View",
  "no-view": "Runs and closes",
  background: "Background",
  tray: "Menu bar",
};

/** A capability as the install dialog describes it: what it allows, and for what. */
export interface Disclosure {
  key: string;
  title: string;
  description: string;
  values: string[];
  broad: boolean;
  /** Why the maintainers accepted a broad grant, from the catalogue entry's `signOffs`. */
  signOff?: string;
}

const CAPABILITY_TEXT: Record<string, [string, string]> = {
  network: ["Connects to the internet", "Sends requests to these hosts only:"],
  "fs.read": ["Reads files", "Only files matching:"],
  "fs.write": ["Changes files", "Only files matching:"],
  clipboard: ["Uses the clipboard", "Access:"],
  "clipboard.history": [
    "Reads your clipboard history",
    "Everything you copied that Spellbar keeps.",
  ],
  shell: ["Runs programs", "Only these programs, with matching arguments:"],
  selection: ["Reads selected text", "The text selected in the app in front."],
  apps: ["Sees your applications", "Installed apps and the app in front."],
  windows: ["Reads and moves windows", "The windows on your screens."],
  notifications: ["Shows notifications", "System notifications."],
  "system.stats": ["Reads how busy the computer is", "CPU, memory and network use."],
  ai: [
    "Uses Spellbar's AI",
    "Prompts go to the model chosen in Settings › AI: on this computer unless a provider is picked.",
  ],
  "ai.tools": [
    "Offers tools to the AI",
    "Functions Spellbar's AI model may call in chat, approved like the rest.",
  ],
  oauth: ["Signs in with a provider", "Through your browser, with these providers:"],
};

/** The order the manifest schema lists capabilities in. */
const ORDER = Object.keys(CAPABILITY_TEXT);

/** The maintainers' sign-offs for broad capabilities, by plugin ID then capability. */
const signOffs = new Map(
  (marketplaceFile.plugins as { id: string; signOffs?: Record<string, string> }[]).map((entry) => [
    entry.id,
    entry.signOffs ?? {},
  ]),
);

/** The maintainers' recorded reasons for a plugin's broad capabilities. */
export function signOffsOf(id: string): Record<string, string> {
  return signOffs.get(id) ?? {};
}

/**
 * What a plugin's capabilities allow, in the order and words of the app's install dialog,
 * with the reasons in `reasons` (a capability → why the maintainers accepted it).
 */
export function disclosures(
  capabilities: Record<string, unknown> = {},
  reasons: Record<string, string> = {},
): Disclosure[] {
  return Object.entries(capabilities)
    .filter(([, value]) => value !== false && !(Array.isArray(value) && value.length === 0))
    .sort(([a], [b]) => ORDER.indexOf(a) - ORDER.indexOf(b))
    .map(([key, value]) => {
      const [title, text] = CAPABILITY_TEXT[key] ?? [key, ""];
      const anyHost = key === "network" && Array.isArray(value) && value.includes("*");
      const description = anyHost ? "Sends requests to any server on the internet." : text;
      const values = anyHost
        ? []
        : Array.isArray(value)
          ? value.map((item) =>
              typeof item === "object" && item !== null && "cmd" in item
                ? `${(item as { cmd: string }).cmd}${"args" in item ? ` /${(item as { args: string }).args}/` : ""}`
                : String(item),
            )
          : [];
      // The app's warnings: any host, the whole home folder or disk, running programs.
      const broad =
        key === "shell" ||
        anyHost ||
        ((key === "fs.read" || key === "fs.write") &&
          values.some((glob) => ["/**", "/**/*", "~/**", "~/**/*", "~", "/"].includes(glob)));
      const signOff = reasons[key];
      return { key, title, description, values, broad, ...(signOff ? { signOff } : {}) };
    });
}

/** Formats a byte count: `106 KB`. */
export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

// ---------------------------------------------------------------------------------------
// READMEs and changelogs

const readmes = import.meta.glob<string>("../../public/extensions/assets/*/README.md", {
  query: "?raw",
  import: "default",
  eager: true,
});

/** Screenshot files of in-repository entries, to map README images onto the catalogue's. */
const metadataFiles = Object.keys(
  import.meta.glob("../../../{extensions,themes}/*/metadata/*.{png,jpg,jpeg,webp,gif}"),
);

const changelogs = import.meta.glob<string>("../../../{extensions,themes}/*/CHANGELOG.md", {
  query: "?raw",
  import: "default",
  eager: true,
});

const processor = await createMarkdownProcessor({ syntaxHighlight: false, gfm: true });

/**
 * The README of an entry as HTML, without its title (the page has one) and without the
 * images the screenshot gallery shows. Links within the entry's folder go to its source.
 */
export async function readmeHtml(entry: Plugin | Theme): Promise<string | undefined> {
  if (!entry.readme) return undefined;
  const text = readmes[`../../public/extensions/${entry.readme}`];
  if (text === undefined) return undefined;

  // The catalogue renames metadata/*.png, in sorted order, to screenshot-<n>.png.
  const folder = entry.source.type === "path" ? entry.source.path : undefined;
  const shots = folder
    ? metadataFiles
        .filter((file) => file.startsWith(`../../../${folder}/metadata/`))
        .map((file) => file.slice(`../../../${folder}/`.length))
        .sort()
    : [];
  const base = folder ? `${github.tree(folder)}/` : undefined;

  const markdown = withoutGeneratedSections(text.replace(/^#\s+.*\n+/, ""))
    .replace(/!\[([^\]]*)\]\(([^)\s]+)[^)]*\)\n?/g, (whole, _alt: string, target: string) => {
      const clean = target.replace(/^\.\//, "");
      if (shots.includes(clean)) return "";
      if (/^(https?:)?\/\//.test(clean)) return whole;
      return "";
    })
    .replace(
      /(?<!!)\[([^\]]+)\]\((?![a-z]+:|#|\/)([^)\s]+)\)/gi,
      (whole, label: string, target: string) =>
        base ? `[${label}](${new URL(target, base).href})` : whole,
    );
  const { code } = await processor.render(markdown);
  return code;
}

/** Releases from an in-repository entry's CHANGELOG, newest first. */
export async function versions(
  entry: Plugin | Theme,
): Promise<{ version: string; date?: string; html: string }[]> {
  if (entry.source.type !== "path" || !entry.source.path) return [];
  const text = changelogs[`../../../${entry.source.path}/CHANGELOG.md`];
  if (!text) return [];
  const sections = text.split(/^## /m).slice(1);
  return Promise.all(
    sections.map(async (section) => {
      const [heading = "", ...body] = section.split("\n");
      const match = /\[?v?(\d+\.\d+\.\d+[^\]\s]*)\]?(?:\s*[-–—]\s*(.+))?/.exec(heading);
      const { code } = await processor.render(body.join("\n"));
      return {
        version: match?.[1] ?? heading.trim(),
        ...(match?.[2] ? { date: match[2].trim() } : {}),
        html: code,
      };
    }),
  );
}
