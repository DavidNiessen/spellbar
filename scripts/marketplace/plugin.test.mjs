import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { describe, it } from "node:test";
import { assetProblems, pngSize } from "./lib/plugin.mjs";

/** A PNG header with this size; enough for the size check. */
function png(width, height) {
  const data = Buffer.alloc(33);
  Buffer.from("89504e470d0a1a0a0000000d49484452", "hex").copy(data);
  data.writeUInt32BE(width, 16);
  data.writeUInt32BE(height, 20);
  return data;
}

function plugin(files) {
  const root = mkdtempSync(join(tmpdir(), "assets-"));
  for (const [path, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  }
  return root;
}

describe("listing assets", () => {
  it("reads PNG sizes", () => {
    assert.deepEqual(pngSize(png(1600, 1000)), { width: 1600, height: 1000 });
    assert.equal(pngSize(Buffer.from("not a png")), null);
  });

  it("passes a complete listing", () => {
    const root = plugin({
      "CHANGELOG.md": "# Changelog\n\n## 1.2.0\n\n- New.\n",
      "README.md": "# X\n\n## Permissions\n\n- `network`: talks to the API.\n\n## Development\n",
      "metadata/1.png": png(1600, 1000),
    });
    assert.deepEqual(
      assetProblems(root, { version: "1.2.0", capabilities: { network: ["a.example"] } }),
      [],
    );
  });

  it("names what is missing", () => {
    const root = plugin({
      "CHANGELOG.md": "# Changelog\n\n## 1.1.0\n",
      "README.md": "# X\n\n## Permissions\n\nNone.\n",
      "metadata/tall.png": png(600, 1200),
    });
    assert.deepEqual(
      assetProblems(root, { version: "1.2.0", capabilities: { network: ["a.example"] } }).map(
        (problem) => `${problem.file}: ${problem.message}`,
      ),
      [
        'CHANGELOG.md: has no "## 1.2.0" section',
        "README.md: the Permissions section does not explain `network`",
        "metadata/tall.png: is 600×1200; screenshots are landscape (at most 2.4 times as wide as high) and at least 800 px wide",
      ],
    );
    const bare = plugin({ "README.md": "# X\n" });
    assert.deepEqual(
      assetProblems(bare, { version: "1.0.0", capabilities: { selection: true } }).map(
        (problem) => problem.file,
      ),
      ["CHANGELOG.md", "README.md", "metadata/"],
    );
  });
});
