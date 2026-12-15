/**
 * `marketplace`: tools for the people who run a marketplace (extensions spec, section 7).
 *
 *   init      write a spellbar-marketplace.json
 *   check     check spellbar-marketplace.json and the plugins it lists
 *   build     build and pack every plugin, write the catalogue (index.json) with the
 *             packages' SHA-256, and sign the catalogue and the packages' build attestations
 *   keygen    make a minisign key pair for signing
 *   sign      sign a file (a catalogue or a package)
 *   verify    check a signature
 *   diff      the capability changes between two catalogues, for review
 *
 * The formats are `schemas/marketplace.v1.json` and `schemas/catalogue.v1.json`; the app reads
 * both with the same rules. Themes listed under `themes` are checked with the app's theme rules
 * (`schemas/theme.v1.json` and contrast) and published as their `theme.json` with its SHA-256.
 */

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, relative, resolve } from "node:path";
import { themeSwatches } from "@spellbar/ui/theme";
import type { ErrorObject } from "ajv";
import Ajv2020 from "ajv/dist/2020.js";
import catalogueSchema from "../../../schemas/catalogue.v1.json" with { type: "json" };
import marketplaceSchema from "../../../schemas/marketplace.v1.json" with { type: "json" };
import manifestSchema from "../../../schemas/plugin-manifest.v1.json" with { type: "json" };
import { MANIFEST_FILE, PACKAGE_EXTENSION, PRODUCT } from "./brand";
import { buildProject } from "./build";
import { type Capabilities, checkManifest, type Manifest, valuePath } from "./manifest";
import {
  generateKey,
  keyIdText,
  publicKeyFile,
  readSecretKey,
  type SecretKey,
  secretKeyFile,
  signData,
  verifyData,
} from "./minisign";
import { bold, dim, green, type Problem, report, say, UsageError, warn } from "./output";
import { packageEntries } from "./pack";
import { findProject } from "./project";
import { type checkThemeFile, checkThemeFolder, THEME_FILE } from "./theme";
import { readZip, writeZip } from "./zip";

/** The file at a marketplace's root. */
export const MARKETPLACE_FILE = "spellbar-marketplace.json";
/** The catalogue a marketplace publishes. */
export const CATALOGUE_FILE = "index.json";
/** The environment variable that may hold the signing key (the secret key file's text). */
export const KEY_ENV = "SPELLBAR_MARKETPLACE_KEY";
const SCHEMA_BASE = "https://davidniessen.github.io/spellbar/schemas/";

const ajv = new Ajv2020({ allErrors: true, strict: false });
ajv.addFormat("regex", () => true);
ajv.addFormat("date-time", (text: string) => !Number.isNaN(Date.parse(text)));
ajv.addSchema(manifestSchema);
const validateMarketplace = ajv.compile(marketplaceSchema);
const validateCatalogue = ajv.compile(catalogueSchema);

/** A source in spellbar-marketplace.json. */
export type PluginSource =
  | string
  | { type: "github"; repo: string; ref?: string; commit?: string; path?: string }
  | { type: "git"; url: string; ref?: string; commit?: string; path?: string }
  | { type: "bundle"; url: string; sha256: string };

export interface Revocation {
  id: string;
  versions: string;
  reason: string;
}

export interface MarketplaceManifest {
  $schema?: string;
  name: string;
  title: string;
  description?: string;
  owner: { name: string; url?: string; email?: string };
  homepage?: string;
  plugins?: {
    id: string;
    source: PluginSource;
    categories?: string[];
    featured?: boolean;
    maintainers?: string[];
    /** A maintainer's sign-off for broad capabilities: capability → why it is needed. */
    signOffs?: Record<string, string>;
  }[];
  themes?: { id: string; source: PluginSource; maintainers?: string[] }[];
  revoked?: Revocation[];
}

export interface CatalogueEntry {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  license?: string;
  categories: string[];
  platforms?: string[];
  engine: string;
  capabilities: Capabilities;
  commands: { name: string; title: string; mode: string; description?: string }[];
  widgets?: { name: string; title: string }[];
  icon?: string;
  readme?: string;
  screenshots?: string[];
  source:
    | { type: "path"; path: string; commit?: string }
    | { type: "git"; url: string; ref?: string; commit?: string; path?: string }
    | { type: "bundle"; url: string };
  package?: { url: string; sha256: string; size?: number; attestation?: string };
  featured?: boolean;
  updated?: string;
}

export interface CatalogueTheme {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  license?: string;
  highContrast?: boolean;
  appearances: string[];
  swatches: string[][];
  file: { url: string; sha256: string; size?: number };
  readme?: string;
  screenshots?: string[];
  source: CatalogueEntry["source"];
  updated?: string;
}

export interface Catalogue {
  $schema?: string;
  format: 1;
  marketplace: {
    name: string;
    title: string;
    description?: string;
    owner: MarketplaceManifest["owner"];
    homepage?: string;
    repository?: string;
    commit?: string;
  };
  generated: string;
  plugins: CatalogueEntry[];
  themes?: CatalogueTheme[];
  revoked?: Revocation[];
}

function schemaProblems(errors: ErrorObject[], file: string): Problem[] {
  return errors
    .filter((error) => error.keyword !== "if")
    .map((error) => ({
      severity: "error" as const,
      file,
      path: valuePath(error.instancePath),
      rule: "schema",
      message:
        error.keyword === "additionalProperties"
          ? `unknown key "${(error.params as { additionalProperty: string }).additionalProperty}"`
          : (error.message ?? "is not valid"),
    }));
}

/** A relative path with `/` separators and no `..`, as the app accepts it ("" for the root). */
export function repositoryPath(path: string): string | null {
  const trimmed = path.replace(/^\.\//, "").replace(/\/+$/, "");
  if (trimmed === "" || trimmed === ".") return "";
  if (trimmed.startsWith("/") || /[\\:]/.test(trimmed)) return null;
  if (trimmed.split("/").some((part) => part === "" || part === "." || part === "..")) return null;
  return trimmed;
}

/** Reads and checks a marketplace's manifest; `root` is the marketplace folder. */
export function checkMarketplace(root: string): {
  manifest: MarketplaceManifest | null;
  problems: Problem[];
} {
  const file = join(root, MARKETPLACE_FILE);
  if (!existsSync(file)) {
    return {
      manifest: null,
      problems: [
        { severity: "error", file, rule: "marketplace", message: `no ${MARKETPLACE_FILE}` },
      ],
    };
  }
  let value: unknown;
  try {
    value = JSON.parse(readFileSync(file, "utf8"));
  } catch (error) {
    return {
      manifest: null,
      problems: [
        {
          severity: "error",
          file,
          rule: "marketplace",
          message: `not valid JSON: ${(error as Error).message}`,
        },
      ],
    };
  }
  const problems = validateMarketplace(value)
    ? []
    : schemaProblems(validateMarketplace.errors ?? [], file);
  if (problems.length > 0) return { manifest: null, problems };
  const manifest = value as MarketplaceManifest;
  const seen = new Set<string>();
  (manifest.plugins ?? []).forEach((entry, index) => {
    const at = `plugins[${index}]`;
    if (seen.has(entry.id)) {
      problems.push({
        severity: "error",
        file,
        path: `${at}.id`,
        rule: "marketplace",
        message: `${entry.id} is listed twice`,
      });
    }
    seen.add(entry.id);
    if (typeof entry.source !== "string") return;
    const path = repositoryPath(entry.source);
    const folder = path === null ? null : join(root, path);
    if (folder === null || !existsSync(join(folder, MANIFEST_FILE))) {
      problems.push({
        severity: "error",
        file,
        path: `${at}.source`,
        rule: "marketplace",
        message: `no ${MANIFEST_FILE} in ${entry.source}`,
      });
      return;
    }
    const checked = checkManifest(readFileSync(join(folder, MANIFEST_FILE), "utf8"), folder);
    problems.push(...checked.problems);
    if (checked.manifest && checked.manifest.id !== entry.id) {
      problems.push({
        severity: "error",
        file,
        path: `${at}.id`,
        rule: "marketplace",
        message: `${entry.source} is ${checked.manifest.id}, not ${entry.id}`,
      });
    }
  });
  (manifest.themes ?? []).forEach((entry, index) => {
    const at = `themes[${index}]`;
    if (seen.has(entry.id)) {
      problems.push({
        severity: "error",
        file,
        path: `${at}.id`,
        rule: "marketplace",
        message: `${entry.id} is listed twice`,
      });
    }
    seen.add(entry.id);
    if (typeof entry.source !== "string") return;
    const path = repositoryPath(entry.source);
    const folder = path === null ? null : join(root, path);
    if (folder === null || !existsSync(join(folder, THEME_FILE))) {
      problems.push({
        severity: "error",
        file,
        path: `${at}.source`,
        rule: "marketplace",
        message: `no ${THEME_FILE} in ${entry.source}`,
      });
      return;
    }
    problems.push(...checkThemeFolder(folder, entry.id).problems);
  });
  return { manifest, problems };
}

/** The `marketplace init` command. */
export function initCommand(
  folder: string,
  options: { name?: string | undefined; title?: string | undefined; owner?: string | undefined },
): number {
  const root = resolve(folder);
  const file = join(root, MARKETPLACE_FILE);
  if (existsSync(file)) throw new UsageError(`${file} exists already`);
  const name = options.name ?? "my-marketplace";
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name) || name.length < 2 || name.length > 40) {
    throw new UsageError(`--name: "${name}" must be lowercase letters and digits joined by -`);
  }
  const manifest: MarketplaceManifest = {
    $schema: `${SCHEMA_BASE}marketplace.v1.json`,
    name,
    title: options.title ?? name,
    description: "",
    owner: { name: options.owner ?? "" },
    plugins: [],
  };
  mkdirSync(root, { recursive: true });
  writeFileSync(file, `${JSON.stringify(manifest, null, 2)}\n`);
  say(`${green("✓")} wrote ${bold(relative(process.cwd(), file) || file)}`);
  say(
    `  ${dim(`add plugins under "plugins", then users add it in ${PRODUCT} with the repository's URL`)}`,
  );
  return 0;
}

/** The `marketplace check` command. */
export function checkCommand(folder: string): number {
  const root = resolve(folder);
  const { manifest, problems } = checkMarketplace(root);
  const errors = report(problems, root);
  if (errors > 0 || !manifest) return 1;
  const themes = (manifest.themes ?? []).length;
  say(
    `${green("✓")} ${manifest.title}: ${(manifest.plugins ?? []).length} plugins${
      themes ? `, ${themes} theme${themes === 1 ? "" : "s"}` : ""
    }`,
  );
  return 0;
}

/** Reads the signing key from `--key <file>` or the environment; `null` for none. */
export function loadKey(file: string | undefined): SecretKey | null {
  if (file) return readSecretKey(readFileSync(file, "utf8"));
  const text = process.env[KEY_ENV];
  return text ? readSecretKey(text) : null;
}

export interface BuildOptions {
  /** Where the catalogue, packages and assets go. */
  out: string;
  /** Build each plugin from source (the default); otherwise pack its committed dist/. */
  build: boolean;
  /** A URL prefix for packages (a release's download URL); default `packages/` next to the
   * catalogue. */
  packageUrl?: string | undefined;
  /** The signing key. */
  key: SecretKey | null;
  /** The marketplace repository's URL. */
  repository?: string | undefined;
  /** Its commit; default `git rev-parse HEAD` when the folder is a git checkout. */
  commit?: string | undefined;
  /** What built the catalogue: the CI run's URL. */
  builder?: string | undefined;
  /** The catalogue's time; default now. */
  generated?: string | undefined;
}

const sha256 = (data: Uint8Array): string => createHash("sha256").update(data).digest("hex");

function gitHead(folder: string): string | undefined {
  const result = spawnSync("git", ["rev-parse", "HEAD"], { cwd: folder, encoding: "utf8" });
  const head = result.status === 0 ? result.stdout.trim() : "";
  return /^[0-9a-f]{40}$/.test(head) ? head : undefined;
}

/** Clones `url` at `ref` (shallow) and checks it is at `commit`; returns the folder. */
function cloneAt(url: string, ref: string | undefined, commit: string, work: string): string {
  const folder = mkdtempSync(join(work, "source-"));
  const run = (...args: string[]) => {
    const result = spawnSync("git", args, { cwd: folder, encoding: "utf8" });
    if (result.status !== 0) {
      throw new Error(`git ${args.join(" ")}: ${result.stderr.trim() || result.error?.message}`);
    }
    return result.stdout.trim();
  };
  run("init", "--quiet");
  run("fetch", "--quiet", "--depth", "1", url, ref ?? commit);
  run("checkout", "--quiet", "--detach", "FETCH_HEAD");
  const head = run("rev-parse", "HEAD");
  if (head !== commit) throw new Error(`${url} ${ref ?? ""} is at ${head}, not ${commit}`);
  return folder;
}

/** Copies a plugin's icon, README and screenshots into `assets/<id>/`. */
function copyAssets(
  files: Map<string, Buffer>,
  manifest: Manifest,
  out: string,
): Pick<CatalogueEntry, "icon" | "readme" | "screenshots"> {
  const folder = join(out, "assets", manifest.id);
  const write = (from: string, stem: string): string | undefined => {
    const data = files.get(from);
    if (!data) return undefined;
    mkdirSync(folder, { recursive: true });
    const name = `${stem}${extname(from)}`;
    writeFileSync(join(folder, name), data);
    return `assets/${manifest.id}/${name}`;
  };
  const icon = manifest.icon ? write(manifest.icon.replace(/^\.\//, ""), "icon") : undefined;
  const readme = write("README.md", "README");
  const screenshots = [...files.keys()]
    .filter((name) => /^metadata\/[^/]+\.(png|jpe?g|webp|gif)$/i.test(name))
    .sort()
    .slice(0, 8)
    .map((name, index) => write(name, `screenshot-${index + 1}`))
    .filter((path): path is string => path !== undefined);
  return {
    ...(icon ? { icon } : {}),
    ...(readme ? { readme } : {}),
    ...(screenshots.length > 0 ? { screenshots } : {}),
  };
}

function entryFromManifest(manifest: Manifest, extraCategories: string[] = []): CatalogueEntry {
  const categories = [...(manifest.categories ?? [])];
  for (const category of extraCategories) {
    if (!categories.includes(category)) categories.push(category);
  }
  return {
    id: manifest.id,
    name: manifest.name,
    version: manifest.version,
    description: manifest.description,
    author: manifest.author,
    ...(manifest.license ? { license: manifest.license } : {}),
    categories,
    ...(manifest.platforms ? { platforms: manifest.platforms } : {}),
    engine: manifest.engine,
    capabilities: manifest.capabilities ?? {},
    commands: (manifest.commands ?? []).map((command) => ({
      name: command.name,
      title: command.title,
      mode: command.mode,
      ...(command.description ? { description: command.description } : {}),
    })),
    ...(manifest.widgets && manifest.widgets.length > 0
      ? { widgets: manifest.widgets.map((widget) => ({ name: widget.name, title: widget.title })) }
      : {}),
    source: { type: "path", path: "" },
  };
}

/** The package of the plugin folder `root`: built (unless told not to) and packed. */
async function packFolder(
  root: string,
  build: boolean,
): Promise<{ manifest: Manifest; archive: Buffer; files: Map<string, Buffer> }> {
  const project = findProject(root);
  if (build) {
    const result = await buildProject(project);
    if (!result.ok || !project.manifest) {
      report(result.problems, project.root);
      throw new Error(`${root}: the build failed`);
    }
  } else if (report(project.problems, project.root) > 0 || !project.manifest) {
    throw new Error(`${root}: the manifest has problems`);
  }
  const entries = packageEntries(project.root);
  const archive = writeZip(entries);
  return {
    manifest: project.manifest,
    archive,
    files: new Map(entries.map((entry) => [entry.name, Buffer.from(entry.data)])),
  };
}

async function readBundle(
  url: string,
  root: string,
): Promise<{ archive: Buffer; manifest: Manifest; files: Map<string, Buffer> }> {
  let archive: Buffer;
  if (url.startsWith("https://")) {
    const response = await fetch(url, { redirect: "follow" });
    if (!response.ok) throw new Error(`${url}: ${response.status} ${response.statusText}`);
    archive = Buffer.from(await response.arrayBuffer());
  } else {
    const path = repositoryPath(url);
    if (path === null || path === "") throw new Error(`${url}: not a relative path`);
    archive = readFileSync(join(root, path));
  }
  const files = new Map(readZip(archive).map((entry) => [entry.name, Buffer.from(entry.data)]));
  const text = files.get(MANIFEST_FILE);
  if (!text) throw new Error(`${url}: no ${MANIFEST_FILE} in the package`);
  return { archive, manifest: JSON.parse(text.toString("utf8")) as Manifest, files };
}

/**
 * The catalogue entry of a theme: its `theme.json` copied to `themes/<id>-<version>.json` with
 * its SHA-256, its README and screenshots to `assets/<id>/`.
 */
async function buildTheme(
  entry: NonNullable<MarketplaceManifest["themes"]>[number],
  root: string,
  out: string,
  work: string,
  commit: string | undefined,
): Promise<CatalogueTheme> {
  const source = entry.source;
  let folder: string | null = null;
  let entrySource: CatalogueEntry["source"];
  if (typeof source === "string") {
    const path = repositoryPath(source) ?? "";
    folder = join(root, path);
    entrySource = { type: "path", path: path || ".", ...(commit ? { commit } : {}) };
  } else if (source.type === "bundle") {
    entrySource = { type: "bundle", url: source.url };
  } else {
    const url = source.type === "github" ? `https://github.com/${source.repo}.git` : source.url;
    if (!source.commit)
      throw new Error(`${entry.id}: themes from other repositories need a commit`);
    const clone = cloneAt(url, source.ref, source.commit, work);
    const path = repositoryPath(source.path ?? "") ?? "";
    folder = join(clone, path);
    entrySource = {
      type: "git",
      url,
      ...(source.ref ? { ref: source.ref } : {}),
      commit: source.commit,
      ...(path ? { path } : {}),
    };
  }
  let checked: ReturnType<typeof checkThemeFile>;
  if (folder !== null) {
    checked = checkThemeFolder(folder, entry.id);
  } else {
    const bundle = source as { url: string; sha256: string };
    let bytes: Buffer;
    if (bundle.url.startsWith("https://")) {
      const response = await fetch(bundle.url, { redirect: "follow" });
      if (!response.ok) throw new Error(`${bundle.url}: ${response.status} ${response.statusText}`);
      bytes = Buffer.from(await response.arrayBuffer());
    } else {
      const path = repositoryPath(bundle.url);
      if (path === null || path === "") throw new Error(`${bundle.url}: not a relative path`);
      bytes = readFileSync(join(root, path));
    }
    if (sha256(bytes) !== bundle.sha256) {
      throw new Error(
        `${entry.id}: the theme file's SHA-256 is ${sha256(bytes)}, not ${bundle.sha256}`,
      );
    }
    const scratch = mkdtempSync(join(work, "theme-"));
    writeFileSync(join(scratch, THEME_FILE), bytes);
    checked = checkThemeFolder(scratch, entry.id);
  }
  const { theme } = checked;
  if (!theme || checked.text === null) {
    report(checked.problems, root);
    throw new Error(`${entry.id}: the theme has problems`);
  }
  const text = checked.text;
  const name = `${theme.id}-${theme.version}.json`;
  mkdirSync(join(out, "themes"), { recursive: true });
  writeFileSync(join(out, "themes", name), text);
  const files = new Map<string, Buffer>();
  if (folder !== null) {
    for (const file of ["README.md", ...listMetadata(folder)]) {
      if (existsSync(join(folder, file))) files.set(file, readFileSync(join(folder, file)));
    }
  }
  const assets = copyAssets(files, { id: theme.id } as Manifest, out);
  const hash = sha256(Buffer.from(text));
  say(`${green("✓")} ${theme.id} ${theme.version}  ${dim(hash)}  ${dim("theme")}`);
  return {
    id: theme.id,
    name: theme.name,
    version: theme.version,
    description: theme.description ?? "",
    author: theme.author,
    ...(theme.license ? { license: theme.license } : {}),
    ...(theme.highContrast ? { highContrast: true } : {}),
    appearances: Object.keys(theme.colors),
    swatches: themeSwatches(theme),
    file: { url: `themes/${name}`, sha256: hash, size: Buffer.byteLength(text) },
    ...(assets.readme ? { readme: assets.readme } : {}),
    ...(assets.screenshots ? { screenshots: assets.screenshots } : {}),
    source: entrySource,
  };
}

/** `metadata/<name>` of every file in a folder's `metadata/`. */
function listMetadata(folder: string): string[] {
  const metadata = join(folder, "metadata");
  if (!existsSync(metadata)) return [];
  return readdirSync(metadata)
    .filter((name) => statSync(join(metadata, name)).isFile())
    .map((name) => `metadata/${name}`);
}

/** Builds the catalogue of the marketplace in `folder`. Returns it. */
export async function buildCatalogue(folder: string, options: BuildOptions): Promise<Catalogue> {
  const root = resolve(folder);
  const { manifest, problems } = checkMarketplace(root);
  if (!manifest || problems.some((problem) => problem.severity === "error")) {
    report(problems, root);
    throw new Error(`${MARKETPLACE_FILE} has problems`);
  }
  const out = resolve(options.out);
  rmSync(out, { recursive: true, force: true });
  mkdirSync(join(out, "packages"), { recursive: true });
  const work = mkdtempSync(join(tmpdir(), "spellbar-marketplace-"));
  const commit = options.commit ?? gitHead(root);
  const plugins: CatalogueEntry[] = [];
  const themes: CatalogueTheme[] = [];
  try {
    for (const entry of manifest.plugins ?? []) {
      const source = entry.source;
      let packed: { manifest: Manifest; archive: Buffer; files: Map<string, Buffer> };
      let entrySource: CatalogueEntry["source"];
      let attestationSource: { repository?: string; commit?: string; path?: string };
      let packageUrl: string | undefined;
      if (typeof source === "string") {
        const path = repositoryPath(source) ?? "";
        packed = await packFolder(join(root, path), options.build);
        entrySource = { type: "path", path: path || ".", ...(commit ? { commit } : {}) };
        attestationSource = {
          ...(options.repository ? { repository: options.repository } : {}),
          ...(commit ? { commit } : {}),
          path: path || ".",
        };
      } else if (source.type === "bundle") {
        packed = await readBundle(source.url, root);
        const actual = sha256(packed.archive);
        if (actual !== source.sha256) {
          throw new Error(`${entry.id}: the bundle's SHA-256 is ${actual}, not ${source.sha256}`);
        }
        packageUrl = source.url.startsWith("https://") ? source.url : undefined;
        entrySource = { type: "bundle", url: source.url };
        attestationSource = { repository: source.url };
      } else {
        const url = source.type === "github" ? `https://github.com/${source.repo}.git` : source.url;
        if (!source.commit) throw new Error(`${entry.id}: external sources need a commit`);
        const clone = cloneAt(url, source.ref, source.commit, work);
        const path = repositoryPath(source.path ?? "") ?? "";
        packed = await packFolder(join(clone, path), options.build);
        entrySource = {
          type: "git",
          url,
          ...(source.ref ? { ref: source.ref } : {}),
          commit: source.commit,
          ...(path ? { path } : {}),
        };
        attestationSource = { repository: url, commit: source.commit, ...(path ? { path } : {}) };
      }
      if (packed.manifest.id !== entry.id) {
        throw new Error(`${entry.id}: the package is ${packed.manifest.id}`);
      }
      const name = `${packed.manifest.id}-${packed.manifest.version}${PACKAGE_EXTENSION}`;
      const hash = sha256(packed.archive);
      if (!packageUrl) writeFileSync(join(out, "packages", name), packed.archive);
      const listed: CatalogueEntry = {
        ...entryFromManifest(packed.manifest, entry.categories),
        ...copyAssets(packed.files, packed.manifest, out),
        source: entrySource,
        package: {
          url: packageUrl ?? `${options.packageUrl ?? "packages/"}${name}`,
          sha256: hash,
          size: packed.archive.length,
        },
        ...(entry.featured ? { featured: true } : {}),
      };
      if (options.key) {
        const statement = {
          attestation: 1,
          id: packed.manifest.id,
          version: packed.manifest.version,
          sha256: hash,
          ...attestationSource,
          ...(options.builder ? { builder: options.builder } : {}),
        };
        writeFileSync(
          join(out, "packages", `${name}.minisig`),
          signData(options.key, packed.archive, JSON.stringify(statement)),
        );
        if (listed.package) listed.package.attestation = `packages/${name}.minisig`;
      }
      plugins.push(listed);
      say(`${green("✓")} ${packed.manifest.id} ${packed.manifest.version}  ${dim(hash)}`);
    }
    for (const entry of manifest.themes ?? []) {
      themes.push(await buildTheme(entry, root, out, work, commit));
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  const catalogue: Catalogue = {
    $schema: `${SCHEMA_BASE}catalogue.v1.json`,
    format: 1,
    marketplace: {
      name: manifest.name,
      title: manifest.title,
      ...(manifest.description ? { description: manifest.description } : {}),
      owner: manifest.owner,
      ...(manifest.homepage ? { homepage: manifest.homepage } : {}),
      ...(options.repository ? { repository: options.repository } : {}),
      ...(commit ? { commit } : {}),
    },
    generated: options.generated ?? new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
    plugins,
    ...(themes.length > 0 ? { themes } : {}),
    ...(manifest.revoked && manifest.revoked.length > 0 ? { revoked: manifest.revoked } : {}),
  };
  if (!validateCatalogue(catalogue)) {
    const found = schemaProblems(validateCatalogue.errors ?? [], CATALOGUE_FILE);
    report(found, out);
    throw new Error("the catalogue does not match its schema");
  }
  const text = `${JSON.stringify(catalogue, null, 2)}\n`;
  writeFileSync(join(out, CATALOGUE_FILE), text);
  if (options.key) {
    const statement = {
      catalogue: 1,
      name: catalogue.marketplace.name,
      generated: catalogue.generated,
    };
    writeFileSync(
      join(out, `${CATALOGUE_FILE}.minisig`),
      signData(options.key, Buffer.from(text), JSON.stringify(statement)),
    );
  }
  return catalogue;
}

/** The `marketplace build` command. */
export async function buildMarketplaceCommand(
  folder: string,
  options: BuildOptions,
): Promise<number> {
  try {
    const catalogue = await buildCatalogue(folder, options);
    const out = resolve(options.out);
    say(
      `${green("✓")} wrote ${bold(join(relative(process.cwd(), out) || out, CATALOGUE_FILE))} with ${catalogue.plugins.length} plugins${options.key ? ", signed" : ""}`,
    );
    if (!options.key) warn(dim(`  not signed: pass --key or set ${KEY_ENV} to sign`));
    return 0;
  } catch (error) {
    warn(`error ${(error as Error).message}`);
    return 1;
  }
}

/** The `marketplace keygen` command: writes `<prefix>.key` and `<prefix>.pub`. */
export function keygenCommand(prefix: string): number {
  const key = generateKey();
  const secret = `${prefix}.key`;
  const pub = `${prefix}.pub`;
  for (const file of [secret, pub]) {
    if (existsSync(file)) throw new UsageError(`${file} exists already`);
  }
  writeFileSync(secret, secretKeyFile(key), { mode: 0o600 });
  writeFileSync(pub, publicKeyFile(key));
  say(`${green("✓")} key ${bold(keyIdText(key.id))}`);
  say(`  secret: ${secret} ${dim(`(keep it in the CI's secret store as ${KEY_ENV})`)}`);
  say(`  public: ${pub} ${dim("(the app pins this)")}`);
  return 0;
}

/** The `marketplace sign` command: writes `<file>.minisig`. */
export function signCommand(
  file: string,
  options: { key: string | undefined; comment?: string },
): number {
  const key = loadKey(options.key);
  if (!key) throw new UsageError(`pass --key <file> or set ${KEY_ENV}`);
  const data = readFileSync(file);
  const comment =
    options.comment ?? JSON.stringify({ file: file.split(/[\\/]/).pop(), sha256: sha256(data) });
  writeFileSync(`${file}.minisig`, signData(key, data, comment));
  say(`${green("✓")} signed ${bold(file)}`);
  return 0;
}

/** The `marketplace verify` command. */
export function verifyCommand(
  file: string,
  options: { pub: string; signature?: string | undefined },
): number {
  const comment = verifyData(
    readFileSync(options.pub, "utf8"),
    readFileSync(file),
    readFileSync(options.signature ?? `${file}.minisig`, "utf8"),
  );
  say(`${green("✓")} good signature: ${comment}`);
  return 0;
}

/** Capability keys that `after` adds or widens compared with `before`. */
export function widened(before: Capabilities = {}, after: Capabilities = {}): string[] {
  const out: string[] = [];
  const keys = new Set([...Object.keys(before), ...Object.keys(after)]) as Set<keyof Capabilities>;
  for (const key of keys) {
    const now = after[key];
    if (now === undefined || now === false) continue;
    const was = before[key];
    if (Array.isArray(now)) {
      const old = Array.isArray(was) ? was.map((item) => JSON.stringify(item)) : [];
      if (now.some((item) => !old.includes(JSON.stringify(item)))) out.push(key);
    } else if (was !== now) {
      out.push(key);
    }
  }
  return out.sort();
}

/** The `marketplace diff` command: what changes between two catalogues, for review. */
export function diffCommand(before: string, after: string, options: { json: boolean }): number {
  const read = (file: string): Catalogue => JSON.parse(readFileSync(file, "utf8")) as Catalogue;
  const old = new Map(read(before).plugins.map((entry) => [entry.id, entry]));
  const changes = read(after).plugins.flatMap((entry) => {
    const previous = old.get(entry.id);
    const added = widened(previous?.capabilities, entry.capabilities);
    if (previous && previous.version === entry.version && added.length === 0) return [];
    return [
      {
        id: entry.id,
        from: previous?.version ?? null,
        to: entry.version,
        widened: added,
      },
    ];
  });
  if (options.json) {
    say(JSON.stringify(changes, null, 2));
  } else {
    for (const change of changes) {
      const versions = change.from ? `${change.from} → ${change.to}` : `new, ${change.to}`;
      const caps = change.widened.length > 0 ? `  asks for more: ${change.widened.join(", ")}` : "";
      say(`${bold(change.id)} ${versions}${caps}`);
    }
  }
  return 0;
}
