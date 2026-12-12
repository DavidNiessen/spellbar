import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";
import { licenseAccepted, licenseProblems } from "./lib/licenses.mjs";

describe("licence expressions", () => {
  it("accepts permissive licences and choices that include one", () => {
    for (const expression of [
      "MIT",
      "Apache-2.0",
      "(MIT OR GPL-3.0-only)",
      "MIT AND ISC",
      "BSD-3-Clause",
    ]) {
      assert.ok(licenseAccepted(expression), expression);
    }
  });

  it("refuses strong copyleft, exceptions, unknown and malformed expressions", () => {
    for (const expression of [
      "GPL-3.0-only",
      "MIT AND GPL-2.0-only",
      "Apache-2.0 WITH LLVM-exception",
      "Proprietary",
      "",
      "(MIT",
      undefined,
    ]) {
      assert.ok(!licenseAccepted(expression), String(expression));
    }
  });
});

describe("licence problems", () => {
  function plugin(pkg, dependencies = {}) {
    const root = mkdtempSync(join(tmpdir(), "licenses-"));
    writeFileSync(join(root, "package.json"), JSON.stringify(pkg));
    for (const [name, meta] of Object.entries(dependencies)) {
      mkdirSync(join(root, "node_modules", name), { recursive: true });
      writeFileSync(
        join(root, "node_modules", name, "package.json"),
        JSON.stringify({ name, version: "1.0.0", ...meta }),
      );
    }
    return root;
  }

  it("checks the manifest, package.json and bundled packages", () => {
    const root = plugin(
      { license: "MIT", dependencies: { "nice-lib": "1", "gpl-lib": "1", react: "19" } },
      {
        "nice-lib": { license: "ISC", dependencies: { "deep-lib": "1" } },
        "deep-lib": { license: "BSD-2-Clause" },
        "gpl-lib": { license: "GPL-3.0-only" },
      },
    );
    assert.deepEqual(
      licenseProblems(root, { license: "MIT" }).map((problem) => problem.message),
      ["bundles gpl-lib@1.0.0, licensed GPL-3.0-only, which is not accepted"],
    );
  });

  it("asks for a licence text when it differs from the repository's, and for external plugins", () => {
    const root = plugin({ license: "Apache-2.0" });
    assert.deepEqual(
      licenseProblems(root, { license: "Apache-2.0" }).map((problem) => problem.file),
      ["LICENSE"],
    );
    const mit = plugin({ license: "MIT" });
    assert.deepEqual(licenseProblems(mit, { license: "MIT" }), []);
    assert.equal(licenseProblems(mit, { license: "MIT" }, { external: true }).length, 1);
  });

  it("needs a licence that is accepted and the same in both files", () => {
    const root = plugin({ license: "MIT" });
    assert.deepEqual(
      licenseProblems(root, { license: "GPL-3.0-only" }).map((problem) => problem.file),
      ["spellbar.json", "package.json", "LICENSE"],
    );
    assert.equal(licenseProblems(root, {})[0].file, "spellbar.json");
  });
});
