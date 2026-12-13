#!/usr/bin/env node
// Publishes the on-device AI models on this repository's GitHub releases and writes the
// manifest the app reads (models/manifest.json).
//
// The app downloads models only from https://github.com/DavidNiessen/spellbar/releases, and
// checks each file against the size and SHA-256 the manifest gives. This script computes
// both from the files you have, points every file at the release, and, only with --upload,
// creates the release with `gh` and uploads the files and the licence texts.
//
//   node scripts/publish-models.mjs --release models-2027.01 \
//     --model chat-small=/models/Qwen3.5-2B-Q4_K_M.gguf \
//     --model chat-mini=/models/Qwen3.5-0.8B-Q4_K_M.gguf \
//     --license LICENSE-Qwen3.5.txt=/models/LICENSE
//
// Without --upload it only prints what it would do and writes the manifest. The models'
// other fields (title, licence, memory, capabilities) are edited in models/manifest.json by
// hand; a model that is not named keeps its files, which must then be in the release too.
//
// A release asset must be smaller than 2 GiB. Split a larger GGUF with llama.cpp's
// `llama-gguf-split --split-max-size 1900M model.gguf model` and pass every part, in order,
// as `--model id=part1,part2,…`: the app loads the first and llama.cpp finds the others.
// Never edit a published release's files: publish a new release and manifest instead, so
// installed copies see the update.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  closeSync,
  createReadStream,
  mkdtempSync,
  openSync,
  readFileSync,
  readSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

export const REPOSITORY = "DavidNiessen/spellbar";
export const RELEASES_PREFIX = `https://github.com/${REPOSITORY}/releases/download/`;
/** GitHub refuses release assets of 2 GiB and more. */
export const MAX_ASSET = 2 * 1024 ** 3 - 1;
const RELEASE_PATTERN = /^models-\d{4}\.\d{2}(\.\d+)?$/;

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const MANIFEST = join(root, "models", "manifest.json");

/** `id=path[,path…]` → `{ id, paths }`. */
export function parseModelArgument(text) {
  const at = text.indexOf("=");
  if (at <= 0 || at === text.length - 1) {
    throw new Error(`--model takes id=path[,path…], not "${text}"`);
  }
  const paths = text
    .slice(at + 1)
    .split(",")
    .map((path) => path.trim())
    .filter(Boolean);
  return { id: text.slice(0, at), paths };
}

/** `name=path` → `{ name, path }`, for licence texts. */
export function parseLicenseArgument(text) {
  const at = text.indexOf("=");
  if (at <= 0 || at === text.length - 1) {
    throw new Error(`--license takes name=path, not "${text}"`);
  }
  return { name: text.slice(0, at), path: text.slice(at + 1) };
}

/** The file name a model's part gets in the release: `<id>.<quantization>.gguf`, or the
 * llama.cpp split names `<id>.<quantization>-00001-of-00003.gguf`. */
export function assetName(entry, index, count) {
  const base = `${entry.id}.${entry.quantization}`;
  if (count === 1) return `${base}.gguf`;
  const part = String(index + 1).padStart(5, "0");
  const total = String(count).padStart(5, "0");
  return `${base}-${part}-of-${total}.gguf`;
}

/**
 * The manifest for `release` with the files of the models in `measured` (id → files with
 * `size` and `sha256`). Every URL points at the release; licence URLs that point at an
 * earlier release move to this one.
 */
export function updateManifest(manifest, release, measured) {
  if (!RELEASE_PATTERN.test(release)) {
    throw new Error(`a release is named models-YYYY.MM, not "${release}"`);
  }
  const ids = new Set(manifest.models.map((entry) => entry.id));
  for (const id of measured.keys()) {
    if (!ids.has(id)) throw new Error(`models/manifest.json has no model "${id}"`);
  }
  const rehome = (url) =>
    url.startsWith(RELEASES_PREFIX)
      ? `${RELEASES_PREFIX}${release}/${url.slice(RELEASES_PREFIX.length).split("/").slice(1).join("/")}`
      : url;
  return {
    ...manifest,
    release,
    models: manifest.models.map((entry) => {
      const files = measured.get(entry.id);
      return {
        ...entry,
        licenseUrl: rehome(entry.licenseUrl),
        files: files
          ? files.map((file, index) => ({
              name: assetName(entry, index, files.length),
              size: file.size,
              sha256: file.sha256,
              url: `${RELEASES_PREFIX}${release}/${assetName(entry, index, files.length)}`,
            }))
          : entry.files.map((file) => ({
              ...file,
              url: `${RELEASES_PREFIX}${release}/${file.name}`,
            })),
      };
    }),
  };
}

async function sha256(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

async function measure(path) {
  const size = statSync(path).size;
  if (size > MAX_ASSET) {
    throw new Error(
      `${path} is ${size} bytes, more than a release asset may be; split it with llama-gguf-split`,
    );
  }
  const header = Buffer.alloc(4);
  const file = openSync(path, "r");
  try {
    readSync(file, header, 0, 4, 0);
  } finally {
    closeSync(file);
  }
  if (header.toString("latin1") !== "GGUF") throw new Error(`${path} is not a GGUF file`);
  return { path, size, sha256: await sha256(path) };
}

function gh(args) {
  execFileSync("gh", args, { stdio: "inherit" });
}

function releaseExists(release) {
  try {
    execFileSync("gh", ["release", "view", release, "--repo", REPOSITORY], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

async function main() {
  const { values } = parseArgs({
    options: {
      release: { type: "string" },
      model: { type: "string", multiple: true, default: [] },
      license: { type: "string", multiple: true, default: [] },
      upload: { type: "boolean", default: false },
    },
  });
  if (!values.release) throw new Error("--release models-YYYY.MM is required");
  const models = values.model.map(parseModelArgument);
  const licenses = values.license.map(parseLicenseArgument);

  const measured = new Map();
  for (const { id, paths } of models) {
    const files = [];
    for (const path of paths) {
      process.stdout.write(`checking ${path}…\n`);
      files.push(await measure(path));
    }
    measured.set(id, files);
  }
  const manifest = JSON.parse(readFileSync(MANIFEST, "utf8"));
  const next = updateManifest(manifest, values.release, measured);
  writeFileSync(MANIFEST, `${JSON.stringify(next, null, 2)}\n`);
  try {
    // In the repository's style, so the commit is only the change.
    execFileSync("pnpm", ["exec", "biome", "format", "--write", MANIFEST], {
      cwd: root,
      stdio: "ignore",
    });
  } catch {
    process.stdout.write("could not format the manifest; run `pnpm exec biome format`\n");
  }
  process.stdout.write(`wrote ${MANIFEST} for ${values.release}\n`);

  const assets = [];
  for (const entry of next.models) {
    const files = measured.get(entry.id);
    files?.forEach((file, index) => {
      assets.push({ path: file.path, name: entry.files[index].name });
    });
  }
  for (const license of licenses) assets.push({ path: license.path, name: license.name });
  for (const asset of assets) process.stdout.write(`  ${asset.name} ← ${asset.path}\n`);

  if (!values.upload) {
    process.stdout.write(
      "Nothing was uploaded. Run again with --upload to publish, then commit the manifest.\n",
    );
    return;
  }
  if (!releaseExists(values.release)) {
    gh([
      "release",
      "create",
      values.release,
      "--repo",
      REPOSITORY,
      "--title",
      `On-device models ${values.release.slice("models-".length)}`,
      "--notes",
      "Models for Spellbar's on-device AI. The app downloads and checks them; see models/manifest.json.",
      "--latest=false",
    ]);
  }
  // gh names an asset after the file it uploads: links with the asset names stand in.
  const staging = mkdtempSync(join(tmpdir(), "spellbar-models-"));
  try {
    for (const asset of assets) {
      const link = join(staging, asset.name);
      symlinkSync(resolve(asset.path), link);
      gh(["release", "upload", values.release, link, "--repo", REPOSITORY, "--clobber"]);
    }
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
  process.stdout.write(`Published ${values.release}. Commit models/manifest.json.\n`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(1);
  });
}
