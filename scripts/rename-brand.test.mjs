import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { applyReplacements, buildReplacements, validateBrand } from "./rename-brand.mjs";

const from = {
  name: "Glinto",
  slug: "glinto",
  identifier: "io.github.davidniessen.glinto",
  repository: "DavidNiessen/project-spotlight",
};
const to = {
  name: "Lumen",
  slug: "lumen",
  identifier: "io.github.davidniessen.lumen",
  repository: "DavidNiessen/lumen",
};

describe("rename-brand", () => {
  const replacements = buildReplacements(from, to);

  it("renames every casing of the product", () => {
    const input = 'name = "glinto-core"\nGLINTO_CONFIG_DIR\nglinto_desktop_lib\nWelcome to Glinto';
    assert.equal(
      applyReplacements(input, replacements),
      'name = "lumen-core"\nLUMEN_CONFIG_DIR\nlumen_desktop_lib\nWelcome to Lumen',
    );
  });

  it("renames identifiers, scopes, repository and Pages URLs", () => {
    const input = [
      '"identifier": "io.github.davidniessen.glinto"',
      '"@glinto/api"',
      "https://github.com/DavidNiessen/project-spotlight",
      "https://davidniessen.github.io/project-spotlight/schemas/a.json",
    ].join("\n");
    assert.equal(
      applyReplacements(input, replacements),
      [
        '"identifier": "io.github.davidniessen.lumen"',
        '"@lumen/api"',
        "https://github.com/DavidNiessen/lumen",
        "https://davidniessen.github.io/lumen/schemas/a.json",
      ].join("\n"),
    );
  });

  it("never re-replaces its own output", () => {
    const swap = buildReplacements(from, { ...from, name: "Glintoo", slug: "glintoo" });
    assert.equal(applyReplacements("Glinto glinto", swap), "Glintoo glintoo");
  });

  it("rejects invalid brands", () => {
    assert.throws(() => validateBrand({ ...from, slug: "Bad Slug" }), /slug/);
    assert.throws(() => validateBrand({ ...from, identifier: "nodots" }), /identifier/);
  });
});
