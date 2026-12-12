import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { build } from "esbuild";
import { describe, expect, it } from "vitest";
import { bundleOptions } from "./bundle";
import { describeLog } from "./dev";
import { tempFolder } from "./fixtures.test-utils";
import { decodeVlq, SourceMaps } from "./sourcemap";

describe("source maps", () => {
  it("decodes VLQ segments", () => {
    expect(decodeVlq("AAAA")).toEqual([0, 0, 0, 0]);
    expect(decodeVlq("AAgBC")).toEqual([0, 0, 16, 1]);
    expect(decodeVlq("D")).toEqual([-1]);
  });

  it("points stack traces of development builds at the sources", async () => {
    const root = tempFolder();
    mkdirSync(join(root, "src"));
    writeFileSync(
      join(root, "src", "todos.tsx"),
      [
        'import { List } from "@spellbar/api";',
        "",
        "function broken(): never {",
        '  throw new Error("boom");',
        "}",
        "",
        "export default function Todos() {",
        "  broken();",
        "  return <List />;",
        "}",
        "",
      ].join("\n"),
    );
    await build(
      bundleOptions(root, { todos: join(root, "src", "todos.tsx") }, { development: true }),
    );
    const built = (await import("node:fs")).readFileSync(join(root, "dist", "todos.js"), "utf8");
    const line =
      built.split("\n").findIndex((text) => text.includes('throw new Error("boom")')) + 1;
    const column = (built.split("\n")[line - 1] ?? "").indexOf("throw") + 1;
    const maps = new SourceMaps(root);
    expect(maps.rewrite(`Error: boom\n    at broken (todos.js?2:${line}:${column})`)).toBe(
      "Error: boom\n    at broken (src/todos.tsx:4:3)",
    );
    // Modules without a map stay as they are.
    expect(maps.rewrite("at x (other.js:1:1)")).toBe("at x (other.js:1:1)");
  });

  it("leaves frames inside the SDK out of dev logs", () => {
    const shown = describeLog(
      {
        plugin: "acme.todos",
        level: "error",
        message:
          "Error: boom\n    at broken (src/todos.tsx:4:3)\n    at invoke (eval_script:22:623)",
      },
      new SourceMaps(tempFolder()),
    );
    expect(shown).toContain("at broken (src/todos.tsx:4:3)");
    expect(shown).not.toContain("eval_script");
  });
});
