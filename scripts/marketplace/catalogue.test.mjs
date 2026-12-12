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
          { id: "spellbar.tips", source: "./spellbar.tips" },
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
        { id: "Bad ID", source: "./x" },
        {
          id: "acme.wiki",
          source: {
            type: "git",
            url: "http://user:pw@git.example.com/wiki",
            ref: "v1",
            commit: COMMIT,
          },
          maintainers: ["@me"],
        },
      ]),
      extra: true,
    });
    assert.deepEqual(
      problems.map((problem) => `${problem.path}: ${problem.message}`),
      [
        'extra: unknown key "extra"',
        'plugins[0].source: a plugin of this repository lives in "./spellbar.tips"',
        "plugins[1].id: keep the list sorted: acme.timer goes before spellbar.tips",
        "plugins[1].source.commit: external plugins are pinned to a full 40-character commit SHA",
        "plugins[2].id: acme.timer is listed twice",
        "plugins[2].source: the official marketplace builds every plugin from source; bundle sources are refused",
        "plugins[3].id: a lowercase reverse-DNS ID such as acme.issues, at most 64 characters",
        "plugins[4].source.url: must be an https URL ending in .git, without credentials",
        "plugins[4].maintainers[0]: a GitHub user name, without @",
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
      catalogue([
        { id: "acme.listed", source: "./acme.listed" },
        { id: "acme.missing", source: "./acme.missing" },
      ]),
      root,
    );
    assert.deepEqual(
      problems.map((problem) => `${problem.path} ${problem.message}`),
      [
        "acme.empty has no spellbar.json",
        'acme.unlisted is not in spellbar-marketplace.json: add { "id": "acme.unlisted", "source": "./acme.unlisted" }',
        "acme.missing is in spellbar-marketplace.json but extensions/acme.missing/ is missing",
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
      { id: "spellbar.github", source: "./spellbar.github", maintainers: ["octo", "DavidNiessen"] },
      { id: "spellbar.tips", source: "./spellbar.tips" },
    ]),
  );

  it("lists in-repo plugins with the owner first, then their maintainers", () => {
    assert.deepEqual(block.split("\n").slice(1, -1), [
      "/extensions/spellbar.github/ @DavidNiessen @octo",
      "/extensions/spellbar.tips/ @DavidNiessen",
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
