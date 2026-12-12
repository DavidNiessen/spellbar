import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { checkTheme, themeFolderProblems } from "./lib/theme.mjs";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const cliBin = join(repoRoot, "packages", "cli", "bin", "spellbar-plugin.js");
const cliBuilt = existsSync(join(repoRoot, "packages", "cli", "dist", "main.js"));

function png(width, height) {
  const data = Buffer.alloc(33);
  Buffer.from("89504e470d0a1a0a0000000d49484452", "hex").copy(data);
  data.writeUInt32BE(width, 16);
  data.writeUInt32BE(height, 20);
  return data;
}

function folder(files) {
  const root = mkdtempSync(join(tmpdir(), "theme-"));
  for (const [path, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(
      join(root, path),
      typeof content === "string" || Buffer.isBuffer(content)
        ? content
        : JSON.stringify(content, null, 2),
    );
  }
  return root;
}

const theme = (overrides = {}) => ({
  format: 1,
  id: "acme.midnight",
  name: "Midnight",
  version: "1.0.0",
  author: "Acme",
  license: "MIT",
  colors: {
    dark: { panel: "#0c1120", text: "#e6edff", textSecondary: "#9fb0d6", accent: "#38bdf8" },
  },
  ...overrides,
});

const complete = (overrides = {}) =>
  folder({
    "theme.json": theme(overrides),
    "README.md": "# Midnight\n",
    "CHANGELOG.md": "# Changelog\n\n## 1.0.0\n\n- First.\n",
    "metadata/1.png": png(1600, 1000),
  });

describe("theme folders", () => {
  it("lists folders that are not in the catalogue or have no theme file", () => {
    const themes = folder({
      "acme.listed/theme.json": "{}",
      "acme.unlisted/theme.json": "{}",
      "acme.empty/README.md": "#",
      "README.md": "# Themes",
    });
    const catalogue = { themes: [{ id: "acme.listed", source: "themes/acme.listed" }] };
    assert.deepEqual(
      themeFolderProblems(catalogue, themes).map((problem) => problem.path),
      ["acme.empty", "acme.unlisted"],
    );
  });
});

describe("a theme's checks", { skip: !cliBuilt && "the plugin tool is not built" }, () => {
  const cli = [process.execPath, cliBin];

  it("pass a complete theme", () => {
    const result = checkTheme({ id: "acme.midnight", root: complete(), cli });
    assert.deepEqual(result.problems, []);
    assert.equal(result.kind, "theme");
    assert.equal(result.version, "1.0.0");
  });

  it("refuse unreadable text, a wrong ID, a missing licence and missing assets", () => {
    const root = folder({
      "theme.json": theme({
        id: "acme.dusk",
        license: undefined,
        colors: {
          dark: { panel: "#0c1120", text: "#2a3040", textSecondary: "#9fb0d6", accent: "#38bdf8" },
        },
      }),
    });
    const rules = checkTheme({ id: "acme.midnight", root, cli }).problems.map(
      (problem) => `${problem.rule} ${problem.file}`,
    );
    assert.deepEqual(rules, [
      "theme theme.json",
      "theme theme.json",
      "license theme.json",
      "assets README.md",
      "assets CHANGELOG.md",
      "assets metadata/",
    ]);
  });

  it("pass weak hints with a warning", () => {
    const root = complete({
      colors: {
        dark: {
          panel: "#0c1120",
          text: "#e6edff",
          textSecondary: "#9fb0d6",
          accent: "#38bdf8",
          placeholder: "#2a3040",
        },
      },
    });
    const { problems } = checkTheme({ id: "acme.midnight", root, cli });
    assert.deepEqual(
      problems.map((problem) => problem.severity),
      ["warning"],
    );
  });
});
