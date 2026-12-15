#!/usr/bin/env node
// The release workflow's helpers (.github/workflows/release.yml): the Tauri configuration of a
// release build, the files a build uploads, the update manifest and the checksums.
//
//   node scripts/release-assets.mjs config --target <triple> [--ai-gpu vulkan] [--out <file>]
//       Writes the configuration merged into the app's for a release build (--config): the
//       bundles for the platform, updater artifacts when TAURI_SIGNING_PRIVATE_KEY is set,
//       Windows signing when its secrets are set, ad-hoc signing on macOS without a
//       certificate, and the Vulkan loader as a Linux package dependency for GPU builds.
//   node scripts/release-assets.mjs collect --target <triple> --version <v> --out <dir>
//       Copies the installers, update packages and signatures a build made from
//       target/<triple>/release/bundle/ into <dir>, under the names the release uses.
//   node scripts/release-assets.mjs latest-json --dir <dir> --tag <tag> --version <v>
//                                               [--notes-file <file>]
//       Writes <dir>/latest.json, the manifest the app's updater reads, from the update
//       packages and their .sig files in <dir>.
//   node scripts/release-assets.mjs checksums --dir <dir>
//       Writes <dir>/SHA256SUMS for every other file in <dir>.
//
// Every asset name and the platform keys of latest.json are decided here, so the website,
// the install guide and the package manager manifests (scripts/update-packaging.mjs) can
// rely on them.

import { createHash } from "node:crypto";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const brand = JSON.parse(readFileSync(join(ROOT, "brand.json"), "utf8"));
/** The app's Tauri configuration. */
const TAURI_CONFIG = join(ROOT, "apps", "desktop", "src-tauri", "tauri.conf.json");

/** The product name, as Tauri names the bundles. */
export const PRODUCT = brand.name;
/** `owner/repo`. */
export const REPOSITORY = brand.repository;

/** @typedef {"macos" | "windows" | "linux"} Os */

/**
 * The operating system and architecture of a Rust target triple, with the architecture
 * spelled as the updater spells it.
 * @param {string} triple
 * @returns {{ os: Os, arch: "x86_64" | "aarch64" }}
 */
export function platformOf(triple) {
  const arch = triple.startsWith("aarch64")
    ? "aarch64"
    : triple.startsWith("x86_64")
      ? "x86_64"
      : null;
  if (!arch) throw new Error(`unsupported architecture in ${triple}`);
  if (triple.includes("apple-darwin")) return { os: "macos", arch };
  if (triple.includes("windows")) return { os: "windows", arch };
  if (triple.includes("linux")) return { os: "linux", arch };
  throw new Error(`unsupported target ${triple}`);
}

/**
 * The configuration merged into tauri.conf.json for a release build.
 *
 * @param {object} options
 * @param {string} options.target the Rust target triple
 * @param {boolean} options.updater whether the updater's private key is available
 * @param {string} options.pubkey the updater's public key in tauri.conf.json
 * @param {"trusted-signing" | "certificate" | null} [options.windowsSigning]
 * @param {{ endpoint?: string, account?: string, profile?: string }} [options.trustedSigning]
 * @param {string} [options.certificateThumbprint]
 * @param {boolean} [options.appleCertificate] whether a Developer ID certificate is set
 * @param {"vulkan" | null} [options.gpu] the AI sidecar's GPU backend
 */
export function releaseConfig({
  target,
  updater,
  pubkey,
  windowsSigning = null,
  trustedSigning = {},
  certificateThumbprint,
  appleCertificate = false,
  gpu = null,
}) {
  const { os, arch } = platformOf(target);
  if (updater && !pubkey.trim()) {
    throw new Error(
      "TAURI_SIGNING_PRIVATE_KEY is set but plugins.updater.pubkey in tauri.conf.json is empty: " +
        "commit the public key that belongs to it (see docs/releasing.md)",
    );
  }
  /** @type {Record<string, any>} */
  const bundle = { createUpdaterArtifacts: updater };
  if (os === "macos") {
    bundle.targets = ["app", "dmg"];
    // Without a Developer ID certificate the app is signed ad hoc, which Apple silicon
    // needs to run it at all; users then open it with right-click › Open once.
    if (!appleCertificate) bundle.macOS = { signingIdentity: "-" };
  } else if (os === "windows") {
    // WiX 3 cannot build ARM64 installers: ARM64 gets the NSIS installer only.
    bundle.targets = arch === "aarch64" ? ["nsis"] : ["nsis", "msi"];
    if (windowsSigning === "trusted-signing") {
      const { endpoint, account, profile } = trustedSigning;
      if (!endpoint || !account || !profile) {
        throw new Error("Trusted Signing needs its endpoint, account and certificate profile");
      }
      bundle.windows = {
        signCommand: `trusted-signing-cli -e ${endpoint} -a ${account} -c ${profile} -d ${PRODUCT} %1`,
      };
    } else if (windowsSigning === "certificate") {
      if (!certificateThumbprint) throw new Error("certificate signing needs the thumbprint");
      bundle.windows = {
        certificateThumbprint,
        digestAlgorithm: "sha256",
        timestampUrl: "http://timestamp.digicert.com",
      };
    }
  } else {
    bundle.targets = ["appimage", "deb", "rpm"];
    if (gpu === "vulkan") {
      // The Vulkan build of the AI sidecar links the Vulkan loader.
      bundle.linux = { deb: { depends: ["libvulkan1"] }, rpm: { depends: ["vulkan-loader"] } };
    }
  }
  return { bundle };
}

/**
 * The release asset name of a file a build made, or `null` for files the release does not
 * carry (the bare .app folder, build leftovers).
 *
 * @param {string} file the file's name in the bundle folder
 * @param {string} triple the build's target
 * @param {string} version
 */
export function assetName(file, triple, version) {
  const { os, arch } = platformOf(triple);
  const signature = file.endsWith(".sig");
  const name = signature ? file.slice(0, -4) : file;
  const suffix = signature ? ".sig" : "";
  if (os === "macos") {
    if (name.endsWith(".dmg")) return file;
    // Tauri calls the update package <Product>.app.tar.gz on both architectures.
    if (name === `${PRODUCT}.app.tar.gz`) {
      return `${PRODUCT}_${version}_${arch === "aarch64" ? "aarch64" : "x64"}.app.tar.gz${suffix}`;
    }
    return null;
  }
  if (os === "windows") {
    return name.endsWith("-setup.exe") || name.endsWith(".msi") ? file : null;
  }
  return name.endsWith(".AppImage") || name.endsWith(".deb") || name.endsWith(".rpm") ? file : null;
}

/** Every file under `dir`, recursively, as paths. */
function walk(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name.endsWith(".app") ? [] : walk(path);
    return [path];
  });
}

/**
 * The architecture an asset's name says, as the updater spells it: Tauri writes `aarch64` or
 * `x64` for macOS, `arm64` or `x64` for Windows, `aarch64`/`arm64` or `amd64` for the Linux
 * packages and `aarch64` or `x86_64` in RPM names.
 * @param {string} name
 */
export function archOf(name) {
  if (/_(aarch64|arm64)[._-]|\.aarch64\.rpm$/.test(name)) return "aarch64";
  if (/_(x64|amd64)[._-]|\.x86_64\.rpm$/.test(name)) return "x86_64";
  return null;
}

/**
 * The updater platform keys an asset serves, most specific first, or `[]` for assets that
 * are not update packages. The updater looks for `<os>-<arch>-<installer>` and then
 * `<os>-<arch>`; the bare key gets the AppImage on Linux and the NSIS installer on Windows.
 *
 * @param {string} name
 * @returns {string[]}
 */
export function updaterKeys(name) {
  const arch = archOf(name);
  if (!arch) return [];
  if (name.endsWith(".app.tar.gz")) return [`darwin-${arch}-app`, `darwin-${arch}`];
  if (name.endsWith("-setup.exe")) return [`windows-${arch}-nsis`, `windows-${arch}`];
  if (name.endsWith(".msi")) return [`windows-${arch}-msi`];
  if (name.endsWith(".AppImage")) return [`linux-${arch}-appimage`, `linux-${arch}`];
  if (name.endsWith(".deb")) return [`linux-${arch}-deb`];
  if (name.endsWith(".rpm")) return [`linux-${arch}-rpm`];
  return [];
}

/**
 * The update manifest for a release.
 *
 * @param {object} options
 * @param {string} options.version
 * @param {string} options.tag
 * @param {string} options.notes release notes, Markdown
 * @param {string} options.pubDate RFC 3339
 * @param {Map<string, string>} options.signatures update package name → its signature
 * @param {Map<string, number>} [options.sizes] update package name → its size in bytes, which
 *   the app shows next to "available" (an extra field the updater passes on)
 * @param {string} [options.repository]
 */
export function latestJson({
  version,
  tag,
  notes,
  pubDate,
  signatures,
  sizes = new Map(),
  repository = REPOSITORY,
}) {
  /** @type {Record<string, { signature: string, url: string, size?: number }>} */
  const platforms = {};
  for (const [name, signature] of [...signatures].sort(([a], [b]) => a.localeCompare(b))) {
    for (const key of updaterKeys(name)) {
      if (platforms[key]) throw new Error(`two update packages for ${key}: ${name}`);
      const size = sizes.get(name);
      platforms[key] = {
        signature: signature.trim(),
        url: `https://github.com/${repository}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(name)}`,
        ...(size === undefined ? {} : { size }),
      };
    }
  }
  if (Object.keys(platforms).length === 0) throw new Error("no signed update packages found");
  const sorted = Object.fromEntries(
    Object.entries(platforms).sort(([a], [b]) => a.localeCompare(b)),
  );
  return { version, notes, pub_date: pubDate, platforms: sorted };
}

/**
 * `SHA256SUMS` in the format `sha256sum -c` reads.
 * @param {{ name: string, sha256: string }[]} files
 */
export function sha256Sums(files) {
  return `${[...files]
    .sort((a, b) => a.name.localeCompare(b.name))
    .map((file) => `${file.sha256}  ${file.name}`)
    .join("\n")}\n`;
}

function sha256(path) {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

function main() {
  const [command, ...rest] = process.argv.slice(2);
  const { values } = parseArgs({
    args: rest,
    options: {
      target: { type: "string" },
      version: { type: "string" },
      tag: { type: "string" },
      out: { type: "string" },
      dir: { type: "string" },
      "notes-file": { type: "string" },
      "ai-gpu": { type: "string" },
      "bundle-dir": { type: "string" },
    },
  });
  const need = (/** @type {keyof typeof values} */ key) => {
    const value = values[key];
    if (!value) throw new Error(`${command} needs --${key}`);
    return String(value);
  };

  if (command === "config") {
    const env = process.env;
    const tauri = JSON.parse(readFileSync(TAURI_CONFIG, "utf8"));
    const signing = env.WINDOWS_SIGNING || null;
    if (signing && signing !== "trusted-signing" && signing !== "certificate") {
      throw new Error(`WINDOWS_SIGNING is trusted-signing or certificate, not ${signing}`);
    }
    const gpu = values["ai-gpu"] || null;
    if (gpu && gpu !== "vulkan") throw new Error(`--ai-gpu takes vulkan, not ${gpu}`);
    const config = releaseConfig({
      target: need("target"),
      updater: Boolean(env.TAURI_SIGNING_PRIVATE_KEY),
      pubkey: tauri.plugins?.updater?.pubkey ?? "",
      windowsSigning: /** @type {any} */ (signing),
      trustedSigning: {
        endpoint: env.AZURE_TRUSTED_SIGNING_ENDPOINT,
        account: env.AZURE_TRUSTED_SIGNING_ACCOUNT,
        profile: env.AZURE_TRUSTED_SIGNING_PROFILE,
      },
      certificateThumbprint: env.WINDOWS_CERTIFICATE_THUMBPRINT,
      appleCertificate: Boolean(env.APPLE_CERTIFICATE),
      gpu: /** @type {any} */ (gpu),
    });
    const text = `${JSON.stringify(config, null, 2)}\n`;
    if (values.out) writeFileSync(values.out, text);
    else process.stdout.write(text);
    return;
  }

  if (command === "collect") {
    const target = need("target");
    const version = need("version");
    const out = need("out");
    const targetDir = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
    const bundleDir = values["bundle-dir"] ?? join(targetDir, target, "release", "bundle");
    mkdirSync(out, { recursive: true });
    let count = 0;
    for (const path of walk(bundleDir)) {
      const name = assetName(basename(path), target, version);
      if (!name) continue;
      copyFileSync(path, join(out, name));
      process.stdout.write(`${name}\n`);
      count += 1;
    }
    if (count === 0) throw new Error(`no installers found in ${bundleDir}`);
    return;
  }

  if (command === "latest-json") {
    const dir = need("dir");
    const signatures = new Map();
    const sizes = new Map();
    for (const name of readdirSync(dir)) {
      if (!name.endsWith(".sig")) continue;
      const asset = name.slice(0, -4);
      if (!existsSync(join(dir, asset))) throw new Error(`${name} has no ${asset}`);
      if (updaterKeys(asset).length) {
        signatures.set(asset, readFileSync(join(dir, name), "utf8"));
        sizes.set(asset, statSync(join(dir, asset)).size);
      }
    }
    const notesFile = values["notes-file"];
    const manifest = latestJson({
      version: need("version"),
      tag: need("tag"),
      notes: notesFile ? readFileSync(notesFile, "utf8").trim() : "",
      pubDate: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
      signatures,
      sizes,
    });
    writeFileSync(join(dir, "latest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
    process.stdout.write(`latest.json: ${Object.keys(manifest.platforms).join(", ")}\n`);
    return;
  }

  if (command === "checksums") {
    const dir = need("dir");
    const files = readdirSync(dir)
      .filter((name) => name !== "SHA256SUMS" && statSync(join(dir, name)).isFile())
      .map((name) => ({ name, sha256: sha256(join(dir, name)) }));
    writeFileSync(join(dir, "SHA256SUMS"), sha256Sums(files));
    process.stdout.write(`SHA256SUMS: ${files.length} files\n`);
    return;
  }

  throw new Error("usage: release-assets.mjs config|collect|latest-json|checksums [options]");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main();
  } catch (error) {
    process.stderr.write(`${error instanceof Error ? error.message : error}\n`);
    process.exit(1);
  }
}
