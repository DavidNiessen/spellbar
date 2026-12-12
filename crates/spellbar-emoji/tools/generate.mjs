#!/usr/bin/env node
// Generates `crates/spellbar-emoji/data/emoji.tsv`, the data behind the emoji and symbol picker.
//
// Sources (all published by the Unicode Consortium under the Unicode License v3):
//
// - emoji-test.txt: every fully-qualified emoji sequence with its group, subgroup, name and
//   the emoji version that introduced it, in CLDR order.
// - CLDR annotations and derived annotations (English, from the cldr-json repository): short
//   names and search keywords for emoji and many other symbols.
// - UnicodeData.txt: character names, for curated symbols that CLDR does not annotate.
//
// The curated text symbols (arrows, math, currency, typography, ...) are listed in
// `symbols.txt` next to this script.
//
// The crate never downloads anything; run this script by hand to move to a newer Unicode or
// CLDR release, then review the diff of the data file and commit it.
//
// Usage:
//   node crates/spellbar-emoji/tools/generate.mjs [--sources <dir>] [--out <file>]
//
//   --sources <dir>  Read source files from <dir> when present there, and store downloaded
//                    ones there, so repeated runs work offline.
//   --out <file>     Where to write the data (default: ../data/emoji.tsv next to this script).
//
// Requires Node.js 22 or later (uses the built-in fetch); no packages.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const EMOJI_VERSION = "18.0";
const UNICODE_VERSION = "18.0.0";
const CLDR_VERSION = "49.0.0";

const CLDR_JSON = `https://raw.githubusercontent.com/unicode-org/cldr-json/${CLDR_VERSION}/cldr-json`;
const UNICODE_TOOLS =
  "https://raw.githubusercontent.com/unicode-org/unicodetools/main/unicodetools/data";

/** Each source with its download locations, tried in order (the official site first). */
const SOURCES = {
  "emoji-test.txt": [
    `https://www.unicode.org/Public/${UNICODE_VERSION}/emoji/emoji-test.txt`,
    `https://www.unicode.org/Public/emoji/${EMOJI_VERSION}/emoji-test.txt`,
    `${UNICODE_TOOLS}/emoji/${EMOJI_VERSION}/emoji-test.txt`,
  ],
  "UnicodeData.txt": [
    `https://www.unicode.org/Public/${UNICODE_VERSION}/ucd/UnicodeData.txt`,
    `${UNICODE_TOOLS}/ucd/${UNICODE_VERSION}/UnicodeData.txt`,
  ],
  "annotations.json": [`${CLDR_JSON}/cldr-annotations-full/annotations/en/annotations.json`],
  "annotationsDerived.json": [
    `${CLDR_JSON}/cldr-annotations-derived-full/annotationsDerived/en/annotations.json`,
  ],
};

/** CLDR names of the five skin tone modifiers, lightest first. */
const TONES = [
  "light skin tone",
  "medium-light skin tone",
  "medium skin tone",
  "medium-dark skin tone",
  "dark skin tone",
];

const SYMBOL_GROUP = "Text Symbols";

const VS16 = "\u{FE0F}";

const here = dirname(fileURLToPath(import.meta.url));

function fail(message) {
  throw new Error(message);
}

async function download(urls) {
  const errors = [];
  for (const url of urls) {
    try {
      const response = await fetch(url, { redirect: "follow" });
      if (response.ok) {
        console.warn(`fetched ${url}`);
        return await response.text();
      }
      errors.push(`${url}: HTTP ${response.status}`);
    } catch (error) {
      errors.push(`${url}: ${error.message}`);
    }
  }
  return fail(`could not download:\n  ${errors.join("\n  ")}`);
}

async function loadSources(cacheDir) {
  const texts = {};
  for (const [name, urls] of Object.entries(SOURCES)) {
    const cached = cacheDir && join(cacheDir, name);
    if (cached && existsSync(cached)) {
      texts[name] = readFileSync(cached, "utf8");
      continue;
    }
    texts[name] = await download(urls);
    if (cached) {
      mkdirSync(cacheDir, { recursive: true });
      writeFileSync(cached, texts[name]);
    }
  }
  return texts;
}

function hex(codePoints) {
  return String.fromCodePoint(...codePoints.map((cp) => Number.parseInt(cp, 16)));
}

function hasSkinTone(text) {
  for (const char of text) {
    const cp = char.codePointAt(0);
    if (cp >= 0x1f3fb && cp <= 0x1f3ff) return true;
  }
  return false;
}

/**
 * Parses emoji-test.txt into fully-qualified records in file (CLDR) order, plus the set of
 * every listed sequence in any qualification, without variation selectors.
 */
function parseEmojiTest(text) {
  const version = /^# Version: (\S+)$/m.exec(text)?.[1];
  if (version !== EMOJI_VERSION) fail(`emoji-test.txt is version ${version}, not ${EMOJI_VERSION}`);
  const records = [];
  const anyQualification = new Set();
  let group = null;
  let subgroup = null;
  const pattern = /^([0-9A-F ]+?)\s*;\s*([a-z-]+)\s*#\s*\S+\s+E(\d+\.\d+)\s+(.+)$/;
  for (const line of text.split("\n")) {
    if (line.startsWith("# group: ")) {
      group = line.slice(9).trim();
      continue;
    }
    if (line.startsWith("# subgroup: ")) {
      subgroup = line.slice(12).trim();
      continue;
    }
    if (line.startsWith("#") || line.trim() === "") continue;
    const match = pattern.exec(line);
    if (!match) fail(`unexpected line in emoji-test.txt: ${line}`);
    const [, codePoints, status, emojiVersion, name] = match;
    const glyph = hex(codePoints.split(" "));
    anyQualification.add(glyph.replaceAll(VS16, ""));
    if (status !== "fully-qualified") continue;
    if (!group || !subgroup) fail(`emoji before the first group: ${line}`);
    records.push({ glyph, status, group, subgroup, version: emojiVersion, testName: name });
  }
  return { records, anyQualification };
}

/** Splits a skin tone variant's name into its base name and tone indices. */
function splitToneName(name) {
  const colon = name.indexOf(": ");
  if (colon < 0) fail(`skin tone variant without qualifiers: ${name}`);
  const head = name.slice(0, colon);
  const parts = name.slice(colon + 2).split(", ");
  const tones = [];
  const rest = [];
  for (const part of parts) {
    const tone = TONES.indexOf(part);
    if (tone >= 0) tones.push(tone);
    else rest.push(part);
  }
  if (tones.length === 0 || tones.length > 2) fail(`unexpected skin tones in: ${name}`);
  return { base: rest.length ? `${head}: ${rest.join(", ")}` : head, tones };
}

/**
 * Splits fully-qualified records into base emoji and attaches the skin tone variants to their
 * base: five for emoji with one person or hand, 25 (a 5 x 5 grid, first person by second
 * person, the diagonal being the uniform tones) for emoji with two people or hands.
 */
function attachSkinTones(records) {
  const bases = [];
  const byName = new Map();
  const variants = [];
  for (const record of records) {
    if (hasSkinTone(record.glyph)) variants.push(record);
    else {
      if (byName.has(record.testName)) fail(`duplicate emoji name: ${record.testName}`);
      byName.set(record.testName, record);
      bases.push(record);
    }
  }
  for (const variant of variants) {
    const { base: baseName, tones } = splitToneName(variant.testName);
    // Mixed tones of the generic two-person sequences are named "kiss: person, person, ...".
    const base = byName.get(baseName) ?? byName.get(baseName.replace(/: person, person$/, ""));
    if (!base) fail(`no base emoji for ${variant.testName}`);
    base.tones ??= { uniform: [], pairs: [] };
    if (tones.length === 1) base.tones.uniform[tones[0]] = variant.glyph;
    else base.tones.pairs[tones[0] * 5 + tones[1]] = variant.glyph;
  }
  for (const base of bases) {
    if (!base.tones) continue;
    const { uniform, pairs } = base.tones;
    for (let i = 0; i < 5; i++) {
      if (!uniform[i]) fail(`${base.testName}: missing ${TONES[i]}`);
    }
    if (pairs.filter(Boolean).length === 0) {
      base.variants = uniform;
      continue;
    }
    const grid = [];
    for (let first = 0; first < 5; first++) {
      for (let second = 0; second < 5; second++) {
        const glyph = first === second ? uniform[first] : pairs[first * 5 + second];
        if (!glyph) fail(`${base.testName}: missing ${TONES[first]}, ${TONES[second]}`);
        grid.push(glyph);
      }
    }
    base.variants = grid;
  }
  return bases;
}

function parseCldr(text, key) {
  const json = JSON.parse(text);
  const root = json[key];
  if (root?.identity?.language !== "en") fail(`unexpected CLDR file for ${key}`);
  return root.annotations;
}

function parseUnicodeData(text) {
  const names = new Map();
  for (const line of text.split("\n")) {
    if (!line) continue;
    const fields = line.split(";");
    names.set(Number.parseInt(fields[0], 16), { name: fields[1], oldName: fields[10] });
  }
  return names;
}

/** Parses the curated symbol list. */
function parseSymbols(text) {
  const symbols = [];
  let subgroup = null;
  for (const [index, raw] of text.split("\n").entries()) {
    const line = raw.replace(/#.*$/, "").trim();
    if (!line) continue;
    if (line.startsWith("@subgroup ")) {
      subgroup = line.slice(10).trim();
      continue;
    }
    const [codePoints, name = "", keywords = ""] = line.split(";").map((field) => field.trim());
    if (!/^[0-9A-F]{4,6}( [0-9A-F]{4,6})*$/.test(codePoints)) {
      fail(`symbols.txt:${index + 1}: bad code points "${codePoints}"`);
    }
    if (!subgroup) fail(`symbols.txt:${index + 1}: symbol before the first @subgroup`);
    symbols.push({
      glyph: hex(codePoints.split(" ")),
      codePoints: codePoints.split(" ").map((cp) => Number.parseInt(cp, 16)),
      subgroup,
      name,
      extra: keywords
        .split(",")
        .map((keyword) => keyword.trim())
        .filter(Boolean),
      line: index + 1,
    });
  }
  return symbols;
}

/** Deduplicates keywords case-insensitively, keeping the first spelling, minus the name. */
function cleanKeywords(name, keywords) {
  const seen = new Set([name.toLowerCase()]);
  const out = [];
  for (const keyword of keywords) {
    const trimmed = keyword.trim();
    const key = trimmed.toLowerCase();
    if (!trimmed || seen.has(key)) continue;
    seen.add(key);
    out.push(trimmed);
  }
  return out;
}

function lookupCldr(cldr, glyph) {
  return (
    cldr.annotations[glyph] ??
    cldr.derived[glyph] ??
    cldr.annotations[glyph.replaceAll(VS16, "")] ??
    cldr.derived[glyph.replaceAll(VS16, "")]
  );
}

function buildEmoji(bases, cldr) {
  return bases.map((base) => {
    const annotation = lookupCldr(cldr, base.glyph);
    if (!annotation) fail(`no CLDR annotation for ${base.glyph} ${base.testName}`);
    const name = annotation.tts?.[0] ?? fail(`no CLDR name for ${base.glyph}`);
    return {
      glyph: base.glyph,
      name,
      group: base.group,
      subgroup: base.subgroup,
      version: base.version,
      keywords: cleanKeywords(name, annotation.default ?? []),
      variants: base.variants ?? null,
    };
  });
}

function buildSymbols(symbols, cldr, unicodeNames, emojiSequences) {
  return symbols.map((symbol) => {
    const where = `symbols.txt:${symbol.line}`;
    if (emojiSequences.has(symbol.glyph.replaceAll(VS16, ""))) {
      fail(`${where}: ${symbol.glyph} is an emoji; remove it from the symbol list`);
    }
    const annotation = lookupCldr(cldr, symbol.glyph);
    const unicodeKeywords = [];
    if (symbol.codePoints.length === 1) {
      const entry = unicodeNames.get(symbol.codePoints[0]);
      if (!entry) fail(`${where}: U+${symbol.codePoints[0].toString(16)} is not assigned`);
      unicodeKeywords.push(entry.name.toLowerCase());
      if (entry.oldName) unicodeKeywords.push(entry.oldName.toLowerCase());
    }
    const name = symbol.name || annotation?.tts?.[0] || unicodeKeywords[0];
    if (!name) fail(`${where}: no name for ${symbol.glyph}`);
    return {
      glyph: symbol.glyph,
      name,
      group: SYMBOL_GROUP,
      subgroup: symbol.subgroup,
      version: "",
      keywords: cleanKeywords(name, [
        ...(annotation?.default ?? []),
        ...symbol.extra,
        ...unicodeKeywords,
      ]),
      variants: null,
    };
  });
}

function validate(entries) {
  const glyphs = new Set();
  const bad = /[\t\n\r|]/;
  for (const entry of entries) {
    if (glyphs.has(entry.glyph)) fail(`duplicate glyph ${entry.glyph}`);
    glyphs.add(entry.glyph);
    const fields = [entry.glyph, entry.name, entry.group, entry.subgroup, ...entry.keywords];
    for (const field of fields) {
      if (!field || bad.test(field) || field.trim() !== field) {
        fail(`invalid field ${JSON.stringify(field)} in ${entry.glyph}`);
      }
    }
    if (/\s/.test(entry.glyph) || entry.variants?.some((variant) => /\s/.test(variant))) {
      fail(`whitespace in the glyph or variants of ${entry.name}`);
    }
  }
}

function render(entries) {
  const lines = [
    "@\tGenerated by crates/spellbar-emoji/tools/generate.mjs; do not edit by hand.",
    `@\tSources: Unicode Emoji ${EMOJI_VERSION} (emoji-test.txt), UnicodeData.txt ${UNICODE_VERSION}, CLDR ${CLDR_VERSION} annotations and derived annotations (en).`,
    "@\tCopyright Unicode, Inc. Distributed under the Unicode License v3; see LICENSE-UNICODE.",
    `@emoji\t${EMOJI_VERSION}`,
    `@cldr\t${CLDR_VERSION}`,
  ];
  let group = null;
  let subgroup = null;
  for (const entry of entries) {
    if (entry.group !== group) {
      group = entry.group;
      subgroup = null;
      lines.push(`G\t${group}`);
    }
    if (entry.subgroup !== subgroup) {
      subgroup = entry.subgroup;
      lines.push(`S\t${subgroup}`);
    }
    const fields = ["E", entry.glyph, entry.name, entry.version, entry.keywords.join("|")];
    if (entry.variants) fields.push(entry.variants.join(" "));
    lines.push(fields.join("\t"));
  }
  return `${lines.join("\n")}\n`;
}

async function main() {
  const { values } = parseArgs({
    options: {
      sources: { type: "string" },
      out: { type: "string", default: join(here, "..", "data", "emoji.tsv") },
    },
  });
  const texts = await loadSources(values.sources && resolve(values.sources));
  const { records, anyQualification } = parseEmojiTest(texts["emoji-test.txt"]);
  const cldr = {
    annotations: parseCldr(texts["annotations.json"], "annotations"),
    derived: parseCldr(texts["annotationsDerived.json"], "annotationsDerived"),
  };
  const emoji = buildEmoji(attachSkinTones(records), cldr);
  const symbols = buildSymbols(
    parseSymbols(readFileSync(join(here, "symbols.txt"), "utf8")),
    cldr,
    parseUnicodeData(texts["UnicodeData.txt"]),
    anyQualification,
  );
  const entries = [...emoji, ...symbols];
  validate(entries);
  const output = render(entries);
  writeFileSync(values.out, output);
  const toned = emoji.filter((entry) => entry.variants).length;
  console.warn(
    `wrote ${values.out}: ${emoji.length} emoji (${toned} with skin tones, ${records.length} sequences), ` +
      `${symbols.length} symbols, ${Buffer.byteLength(output)} bytes`,
  );
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
