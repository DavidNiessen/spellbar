/** Temporary plugin folders for the tests. */

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach } from "vitest";

const folders: string[] = [];

afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

/** A temporary folder, removed after the test. */
export function tempFolder(): string {
  const folder = mkdtempSync(join(tmpdir(), "spellbar-cli-"));
  folders.push(folder);
  return folder;
}

/** A valid manifest, with `overrides` merged in. */
export function manifest(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    id: "acme.todo",
    name: "Todo",
    version: "1.0.0",
    description: "To-dos in the bar.",
    author: "acme",
    engine: "^1.0.0",
    commands: [{ name: "todos", title: "Show To-dos", mode: "view" }],
    ...overrides,
  };
}

/** Writes a plugin folder with these files (objects are written as JSON). */
export function plugin(files: Record<string, string | object | Buffer | undefined>): string {
  const root = tempFolder();
  for (const [path, content] of Object.entries(files)) {
    if (content === undefined) continue;
    const target = join(root, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(
      target,
      typeof content === "string" || Buffer.isBuffer(content)
        ? content
        : JSON.stringify(content, null, 2),
    );
  }
  return root;
}
