import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";
import {
  codeownersBlock,
  folderProblems,
  validateCatalogue,
  withCodeownersBlock,
} from "./lib/catalogue.mjs";

const COMMIT = "3f9c2e1d4b5a69788766554433221100ffeeddcc";

const catalogue = (plugins) => ({
  name: "spellbar",
  title: "Spellbar",
  owner: { name: "Spellbar" },
  description: "Official plugins.",
  plugins,
  themes: [],
});

describe("catalogue rules", () => {
  it("accepts in-repo and pinned external plugins", () => {
    assert.deepEqual(
      validateCatalogue(
        catalogue([
          {
            id: "acme.timer",
            source: { type: "github", repo: "acme/timer", ref: "v1.4.0", commit: COMMIT },
            maintainers: ["acme-dev"],
          },
          { id: "spellbar.tips", source: "extensions/spellbar.tips", featured: true },
          {
            id: "zed.wiki",
            source: {
              type: "git",
              url: "https://git.example.com/wiki.git",
              ref: "v2",
              commit: COMMIT,
            },
          },
        ]),
      ),
      [],
    );
  });

  it("names every problem with its path", () => {
    const problems = validateCatalogue({
      ...catalogue([
        { id: "spellbar.tips", source: "./elsewhere" },
        { id: "acme.timer", source: { type: "github", repo: "acme/timer", ref: "v1" } },
        {
          id: "acme.timer",
          source: { type: "bundle", url: "https://x.example/a.spellbar", sha256: "00" },
        },
        {
          id: "acme.wiki",
          source: {
            type: "git",
            url: "https://user:pw@git.example.com/wiki",
            commit: COMMIT.toUpperCase(),
            path: "plugin",
          },
        },
      ]),
      name: "acme-tools",
      description: "",
    });
    assert.deepEqual(
      problems.map((problem) => `${problem.path}: ${problem.message}`),
      [
        'name: the official marketplace is named "spellbar"',
        "description: must say what the marketplace is",
        'plugins[0].source: a plugin of this repository lives in "extensions/spellbar.tips"',
        "plugins[1].id: keep the list sorted: acme.timer goes before spellbar.tips",
        "plugins[1].source.commit: external plugins are pinned to a full commit ID in lowercase",
        "plugins[2].id: acme.timer is listed twice",
        "plugins[2].source: the official marketplace builds every plugin from source; bundle sources are refused",
        "plugins[3].source.url: must be an https URL without credentials",
        "plugins[3].source.path: external plugins keep spellbar.json at their repository's root",
        "plugins[3].source.ref: external plugins name the tag or branch they come from",
        "plugins[3].source.commit: external plugins are pinned to a full commit ID in lowercase",
      ],
    );
  });

  it("keeps themes in themes/ and IDs unique across plugins and themes", () => {
    const problems = validateCatalogue({
      ...catalogue([{ id: "spellbar.tips", source: "extensions/spellbar.tips" }]),
      themes: [
        { id: "spellbar.dusk", source: "extensions/spellbar.dusk" },
        { id: "spellbar.tips", source: "themes/spellbar.tips" },
      ],
    });
    assert.deepEqual(
      problems.map((problem) => `${problem.path}: ${problem.message}`),
      [
        'themes[0].source: a theme of this repository lives in "themes/spellbar.dusk"',
        "themes[1].id: spellbar.tips is listed twice",
      ],
    );
  });

  it("takes sign-offs only for broad capabilities, each with a reason", () => {
    const problems = validateCatalogue(
      catalogue([
        {
          id: "acme.feeds",
          source: "extensions/acme.feeds",
          signOffs: { network: "Reads the feeds the user adds.", shell: " ", ai: "Summaries." },
        },
      ]),
    );
    assert.deepEqual(
      problems.map((problem) => `${problem.path}: ${problem.message}`),
      [
        "plugins[0].signOffs.shell: must say why the plugin needs it",
        "plugins[0].signOffs.ai: only network, fs.read, fs.write, shell, clipboard.history take a sign-off",
      ],
    );
  });

  it("matches folders and entries", () => {
    const root = mkdtempSync(join(tmpdir(), "catalogue-"));
    for (const folder of ["acme.listed", "acme.unlisted", "acme.empty"])
      mkdirSync(join(root, folder));
    writeFileSync(join(root, "acme.listed", "spellbar.json"), "{}");
    writeFileSync(join(root, "acme.unlisted", "spellbar.json"), "{}");
    const problems = folderProblems(
      catalogue([{ id: "acme.listed", source: "extensions/acme.listed" }]),
      root,
    );
    assert.deepEqual(
      problems.map((problem) => `${problem.path} ${problem.message}`),
      [
        "acme.empty has no spellbar.json",
        'acme.unlisted is not in spellbar-marketplace.json: add { "id": "acme.unlisted", "source": "extensions/acme.unlisted" }',
      ],
    );
  });
});

describe("CODEOWNERS", () => {
  const block = codeownersBlock(
    catalogue([
      {
        id: "acme.timer",
        source: { type: "github", repo: "acme/timer", ref: "v1", commit: COMMIT },
      },
      {
        id: "spellbar.github",
        source: "extensions/spellbar.github",
        maintainers: ["octo", "DavidNiessen"],
      },
      { id: "spellbar.tips", source: "extensions/spellbar.tips" },
    ]),
  );

  it("lists in-repo plugins with the owner first, then their maintainers", () => {
    assert.deepEqual(block.split("\n").slice(1, -1), [
      "/extensions/spellbar.github/ @DavidNiessen @octo",
      "/extensions/spellbar.tips/ @DavidNiessen",
    ]);
  });

  it("lists in-repo themes too", () => {
    const themes = codeownersBlock({
      ...catalogue([]),
      themes: [{ id: "spellbar.dusk", source: "themes/spellbar.dusk", maintainers: ["octo"] }],
    });
    assert.deepEqual(themes.split("\n").slice(1, -1), [
      "/themes/spellbar.dusk/ @DavidNiessen @octo",
    ]);
  });

  it("replaces only its own block", () => {
    const first = withCodeownersBlock("* @DavidNiessen\n", block);
    assert.ok(first.startsWith("* @DavidNiessen\n\n# --- Marketplace plugins"));
    const edited = `${first}/docs/ @someone\n`;
    assert.equal(withCodeownersBlock(edited, block), edited);
    const changed = withCodeownersBlock(edited, codeownersBlock(catalogue([])));
    assert.ok(!changed.includes("spellbar.tips"));
    assert.ok(changed.endsWith("/docs/ @someone\n"));
  });
});
