import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { plugin, tempFolder } from "./fixtures.test-utils";
import { packageEntries, packCommand } from "./pack";
import { readZip, writeZip } from "./zip";

describe("zip", () => {
  it("round-trips entries and is reproducible", () => {
    const entries = [
      { name: "b.txt", data: Buffer.from("b".repeat(1000)) },
      { name: "a/ä.json", data: Buffer.from('{"x":1}') },
    ];
    const archive = writeZip(entries);
    expect(writeZip([...entries].reverse()).equals(archive)).toBe(true);
    expect(readZip(archive).map((entry) => [entry.name, entry.data.toString()])).toEqual([
      ["a/ä.json", '{"x":1}'],
      ["b.txt", "b".repeat(1000)],
    ]);
  });
});

describe("pack", () => {
  it("packs the built plugin without sources or source maps", async () => {
    const root = plugin({
      "spellbar.json": {
        id: "acme.todo",
        name: "Todo",
        version: "1.2.0",
        description: "To-dos.",
        author: "acme",
        engine: "^1.0.0",
        commands: [{ name: "todos", title: "Show To-dos", mode: "no-view" }],
      },
      "README.md": "# Todo\n",
      "src/todos.ts":
        'import { showHud } from "@spellbar/api";\nexport default () => showHud("hi");\n',
      "src/todos.test.ts": "",
      "dist/todos.js.map": "{}",
      "assets/icon.svg": "<svg/>",
      "node_modules/x/index.js": "",
    });
    const out = join(tempFolder(), "out.spellbar");
    expect(await packCommand(root, { out, build: true })).toBe(0);
    const archive = readFileSync(out);
    const entries = readZip(archive);
    expect(entries.map((entry) => entry.name)).toEqual([
      "README.md",
      "assets/icon.svg",
      "dist/todos.js",
      "spellbar.json",
    ]);
    const module = entries.find((entry) => entry.name === "dist/todos.js")?.data.toString();
    expect(module).toContain('from "@spellbar/api"');
    // The same sources give the same package.
    const again = join(tempFolder(), "again.spellbar");
    await packCommand(root, { out: again, build: true });
    const hash = (path: string) => createHash("sha256").update(readFileSync(path)).digest("hex");
    expect(hash(again)).toBe(hash(out));
    expect(packageEntries(root).length).toBe(4);
  });
});
