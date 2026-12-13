import { readFileSync } from "node:fs";
import { join } from "node:path";
import { themeSwatches } from "@spellbar/ui/theme";
import { describe, expect, it } from "vitest";
import { tempFolder } from "./fixtures.test-utils";
import { buildCatalogue, checkMarketplace, MARKETPLACE_FILE } from "./marketplace";
import { checkThemeFile, checkThemeFolder } from "./theme";
import { writeFiles } from "./theme.test-utils";

const midnight = {
  format: 1,
  id: "acme.midnight",
  name: "Midnight",
  version: "1.2.0",
  author: "Acme",
  license: "MIT",
  colors: {
    dark: { panel: "#0c1120", text: "#e6edff", textSecondary: "#9fb0d6", accent: "#38bdf8" },
  },
};

function marketplace(theme: object = midnight, id = "acme.midnight") {
  const root = tempFolder();
  writeFiles(root, {
    "themes/midnight/theme.json": theme,
    "themes/midnight/README.md": "# Midnight\n",
    "themes/midnight/metadata/1.png": Buffer.from("png"),
    [MARKETPLACE_FILE]: {
      name: "acme-tools",
      title: "Acme Tools",
      owner: { name: "Acme" },
      themes: [{ id, source: "themes/midnight" }],
    },
  });
  return root;
}

describe("theme check", () => {
  it("accepts a theme and lists its swatches", () => {
    const root = marketplace();
    const { theme, problems } = checkThemeFolder(join(root, "themes/midnight"), "acme.midnight");
    expect(problems).toEqual([]);
    expect(theme && themeSwatches(theme)).toEqual([["#0c1120", "#e6edff", "#38bdf8", "#e6edff"]]);
  });

  it("reports schema problems by path", () => {
    const root = marketplace({ ...midnight, glow: true, version: "1" });
    const { theme, problems } = checkThemeFile(join(root, "themes/midnight/theme.json"));
    expect(theme).toBeNull();
    expect(problems.map((problem) => [problem.rule, problem.path ?? ""])).toEqual([
      ["schema", ""],
      ["schema", "version"],
    ]);
  });

  it("refuses unreadable text and warns about weak hints", () => {
    const weak = structuredClone(midnight);
    weak.colors.dark.text = "#3a4050";
    const refused = checkThemeFolder(join(marketplace(weak), "themes/midnight"));
    expect(refused.theme).toBeNull();
    expect(refused.problems[0]).toMatchObject({
      severity: "error",
      rule: "contrast",
      path: "colors.dark.text",
    });
    const hints = structuredClone(midnight) as typeof midnight & {
      colors: { dark: { placeholder?: string } };
    };
    hints.colors.dark.placeholder = "#2a3040";
    const warned = checkThemeFolder(join(marketplace(hints), "themes/midnight"));
    expect(warned.theme).not.toBeNull();
    expect(warned.problems).toEqual([
      expect.objectContaining({
        severity: "warning",
        rule: "contrast",
        path: "colors.dark.placeholder",
      }),
    ]);
  });

  it("is part of marketplace check, with the ID the marketplace lists", () => {
    expect(checkMarketplace(marketplace()).problems).toEqual([]);
    const wrongId = checkMarketplace(marketplace(midnight, "acme.dusk")).problems;
    expect(wrongId.map((problem) => problem.message)).toEqual([
      "is acme.midnight, but the marketplace lists acme.dusk",
    ]);
  });
});

describe("marketplace build with themes", () => {
  it("publishes the theme file with its SHA-256, README and screenshots", async () => {
    const root = marketplace();
    const out = join(tempFolder(), "site");
    const catalogue = await buildCatalogue(root, {
      out,
      build: false,
      key: null,
      commit: "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c",
      generated: "2026-12-12T10:00:00Z",
    });
    expect(catalogue.themes).toEqual([
      expect.objectContaining({
        id: "acme.midnight",
        version: "1.2.0",
        appearances: ["dark"],
        file: expect.objectContaining({ url: "themes/acme.midnight-1.2.0.json" }),
        readme: "assets/acme.midnight/README.md",
        screenshots: ["assets/acme.midnight/screenshot-1.png"],
        source: {
          type: "path",
          path: "themes/midnight",
          commit: "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c",
        },
      }),
    ]);
    const file = readFileSync(join(out, "themes/acme.midnight-1.2.0.json"));
    const { createHash } = await import("node:crypto");
    expect(createHash("sha256").update(file).digest("hex")).toBe(
      catalogue.themes?.[0]?.file.sha256,
    );
  });
});
