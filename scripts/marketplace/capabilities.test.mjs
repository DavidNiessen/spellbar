import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { capabilityDiff, labels, markdownReport } from "./lib/capabilities.mjs";

describe("capability diff", () => {
  it("lists what a new plugin asks for", () => {
    const diff = capabilityDiff(null, {
      capabilities: { network: ["api.github.com"], selection: true },
    });
    assert.deepEqual(
      diff.map((row) => [row.key, row.added, row.widened]),
      [
        ["network", ["api.github.com"], true],
        ["selection", ["on"], true],
      ],
    );
  });

  it("tells widening from narrowing and flags what needs a maintainer", () => {
    const before = {
      capabilities: {
        network: ["a.example.com"],
        clipboard: ["read", "write"],
        "fs.read": ["~/Notes/**"],
      },
    };
    const after = {
      capabilities: {
        network: ["a.example.com", "*"],
        clipboard: ["write"],
        "fs.read": ["~/Notes/**"],
        shell: [{ cmd: "git", args: "^status$" }],
      },
    };
    const diff = capabilityDiff(before, after);
    assert.deepEqual(
      diff.map((row) => ({
        key: row.key,
        added: row.added,
        removed: row.removed,
        widened: row.widened,
        sensitive: row.sensitive,
      })),
      [
        { key: "network", added: ["*"], removed: [], widened: true, sensitive: true },
        { key: "clipboard", added: [], removed: ["read"], widened: false, sensitive: false },
        { key: "shell", added: ["git /^status$/"], removed: [], widened: true, sensitive: true },
      ],
    );
  });

  it("an unchanged manifest has no diff", () => {
    const manifest = { capabilities: { network: ["a.example.com"] } };
    assert.deepEqual(capabilityDiff(manifest, structuredClone(manifest)), []);
  });
});

describe("report", () => {
  const results = [
    {
      id: "acme.timer",
      version: "1.1.0",
      previousVersion: "1.0.0",
      isNew: false,
      external: {
        label: "acme/timer@v1.1.0",
        link: "https://github.com/acme/timer/tree/abc",
        bumped: true,
      },
      sha256: "a".repeat(64),
      diff: capabilityDiff({ capabilities: {} }, { capabilities: { notifications: true } }),
      problems: [],
    },
    {
      id: "spellbar.tips",
      version: "1.0.0",
      previousVersion: null,
      isNew: true,
      sha256: null,
      diff: [],
      problems: [
        {
          severity: "error",
          file: "src/a.ts",
          line: 3,
          rule: "no-eval",
          message: "eval | runs text",
        },
      ],
    },
  ];

  it("labels the pull request", () => {
    assert.deepEqual(labels(results), [
      "capabilities-widened",
      "checks-failed",
      "maintainer-review",
      "new-plugin",
    ]);
  });

  it("writes a comment with results, capabilities and problems", () => {
    const report = markdownReport(results, { base: "origin/master" });
    assert.match(report, /^<!-- spellbar-marketplace-check -->/);
    assert.match(
      report,
      /\| `acme\.timer` \| 1\.0\.0 → 1\.1\.0 \| \[acme\/timer@v1\.1\.0\]\(https:\/\/github\.com\/acme\/timer\/tree\/abc\) \| ✅ passed \| `aaaaaaaaaaaaaaaa…` \|/,
    );
    assert.match(report, /\| `notifications` \| — \| `on` \| ➕ `on` \|/);
    assert.match(report, /❌ `src\/a\.ts:3` \(no-eval\) eval \\\| runs text/);
    assert.match(
      report,
      /Labels: `capabilities-widened`, `checks-failed`, `maintainer-review`, `new-plugin`/,
    );
  });
});
