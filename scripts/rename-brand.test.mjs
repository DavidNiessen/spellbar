import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";
import {
  applyReplacements,
  brandModule,
  brandModulePath,
  buildReplacements,
  linkSchemes,
  nextBrandFile,
  nextMove,
  syncGenerated,
  validateBrand,
  withSchemes,
} from "./rename-brand.mjs";

// Made-up names, so the tool's own rename never touches these fixtures.
const from = {
  name: "Oldname",
  slug: "oldname",
  identifier: "io.example.oldname",
  repository: "Owner/old-repo",
};
const to = {
  name: "Lumen",
  slug: "lumen",
  identifier: "io.example.lumen",
  repository: "Owner/lumen",
};

describe("rename-brand", () => {
  const replacements = buildReplacements(from, to);

  it("renames every casing of the product", () => {
    const input = [
      'name = "oldname-core"',
      "OLDNAME_CONFIG_DIR",
      "oldname_desktop_lib",
      "Welcome to Oldname",
      "window.__OLDNAME__ = globalThis.__oldnameApi",
    ].join("\n");
    assert.equal(
      applyReplacements(input, replacements),
      [
        'name = "lumen-core"',
        "LUMEN_CONFIG_DIR",
        "lumen_desktop_lib",
        "Welcome to Lumen",
        "window.__LUMEN__ = globalThis.__lumenApi",
      ].join("\n"),
    );
  });

  it("renames the command line, plugin CLI, files, scheme and script headers", () => {
    const input = [
      "oldname toggle",
      "npx oldname-plugin build",
      "oldname.json and hello.oldname",
      "oldname://search?q=x",
      "# @oldname.title Hello",
    ].join("\n");
    assert.equal(
      applyReplacements(input, replacements),
      [
        "lumen toggle",
        "npx lumen-plugin build",
        "lumen.json and hello.lumen",
        "lumen://search?q=x",
        "# @lumen.title Hello",
      ].join("\n"),
    );
  });

  it("renames identifiers, scopes, repository and Pages URLs", () => {
    const input = [
      '"identifier": "io.example.oldname"',
      '"@oldname/api"',
      "https://github.com/Owner/old-repo",
      "https://owner.github.io/old-repo/schemas/a.json",
    ].join("\n");
    assert.equal(
      applyReplacements(input, replacements),
      [
        '"identifier": "io.example.lumen"',
        '"@lumen/api"',
        "https://github.com/Owner/lumen",
        "https://owner.github.io/lumen/schemas/a.json",
      ].join("\n"),
    );
  });

  it("uses dashes in kebab case and underscores elsewhere for multi-word slugs", () => {
    const multi = buildReplacements(from, { ...to, name: "Spell Bar", slug: "spell-bar" });
    assert.equal(
      applyReplacements("oldname-core oldname_core OLDNAME_X Oldname", multi),
      "spell-bar-core spell_bar_core SPELL_BAR_X Spell Bar",
    );
  });

  it("keeps columns aligned when the name changes length", () => {
    const longer = buildReplacements(from, { ...to, name: "Longername", slug: "longername" });
    assert.equal(
      applyReplacements("  oldname-core/     search\n  other/            text\noldname  x", longer),
      "  longername-core/  search\n  other/            text\nlongername  x",
    );
    assert.equal(
      applyReplacements("| oldname   | a |\n| --------- | - |", replacements),
      "| lumen     | a |\n| --------- | - |",
    );
  });

  it("never re-replaces its own output", () => {
    const swap = buildReplacements(from, { ...from, name: "Oldnamee", slug: "oldnamee" });
    assert.equal(applyReplacements("Oldname oldname", swap), "Oldnamee oldnamee");
  });

  it("is idempotent: renaming to the current brand changes nothing", () => {
    assert.deepEqual(buildReplacements(from, from), []);
    assert.equal(applyReplacements("oldname Oldname", []), "oldname Oldname");
  });

  it("moves the shallowest renamed folder first, then files", () => {
    const paths = [
      "crates/oldname-core/src/lib.rs",
      "crates/oldname-core/Cargo.toml",
      "examples/hello/oldname.json",
      "README.md",
    ];
    assert.deepEqual(nextMove(paths, replacements), {
      from: "crates/oldname-core",
      to: "crates/lumen-core",
    });
    assert.deepEqual(nextMove(paths.slice(2), replacements), {
      from: "examples/hello/oldname.json",
      to: "examples/hello/lumen.json",
    });
    assert.equal(nextMove(["README.md"], replacements), null);
  });

  it("records the old brand under previous, newest first, once, as a link alias", () => {
    const older = { ...from, name: "Older", slug: "older", identifier: "io.example.older" };
    const file = nextBrandFile({ ...from, previous: [older] }, to);
    assert.deepEqual(
      file.previous?.map((brand) => [brand.slug, brand.linkAlias]),
      [
        ["oldname", true],
        ["older", false],
      ],
    );
    assert.equal(file.name, "Lumen");
    assert.deepEqual(linkSchemes(file), ["lumen", "oldname"]);
    // Running again with the same brand keeps the history as it is.
    assert.deepEqual(nextBrandFile(file, to).previous, file.previous);
    // Taking back an earlier name removes it from the history.
    assert.deepEqual(
      nextBrandFile(file, older).previous?.map((brand) => brand.slug),
      ["lumen", "oldname"],
    );
  });

  it("generates the Rust brand module", () => {
    const module = brandModule(nextBrandFile(from, to));
    assert.match(module, /pub const CURRENT: Brand = Brand \{\n {4}name: "Lumen",/);
    assert.match(module, /pub const PREVIOUS: &\[Brand\] = &\[Brand \{\n {4}name: "Oldname",/);
    assert.match(module, /pub const LINK_ALIASES: &\[&str\] = &\["oldname"\];/);
    assert.match(brandModule(from), /pub const PREVIOUS: &\[Brand\] = &\[\];/);
    assert.match(brandModule(from), /pub const LINK_ALIASES: &\[&str\] = &\[\];/);
    assert.equal(brandModulePath(to), "crates/lumen-core/src/brand.rs");
  });

  it("sets the registered link schemes", () => {
    const config =
      '{\n  "deep-link": {\n    "desktop": {\n      "schemes": ["oldname"]\n    }\n  }\n}\n';
    assert.equal(
      withSchemes(config, ["lumen", "oldname"]),
      '{\n  "deep-link": {\n    "desktop": {\n      "schemes": ["lumen", "oldname"]\n    }\n  }\n}\n',
    );
  });

  it("keeps the generated files in sync with brand.json", () => {
    const root = join(import.meta.dirname, "..");
    const brand = JSON.parse(readFileSync(join(root, "brand.json"), "utf8"));
    assert.deepEqual(
      syncGenerated(root, brand, false),
      [],
      "run `pnpm rename-brand` to regenerate them",
    );
  });

  it("rejects invalid brands", () => {
    assert.throws(() => validateBrand({ ...from, slug: "Bad Slug" }), /slug/);
    assert.throws(() => validateBrand({ ...from, identifier: "nodots" }), /identifier/);
  });
});
