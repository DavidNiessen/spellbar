/**
 * `test`: runs the plugin's tests (`src/**\/*.test.ts(x)`) with Vitest in Node. Tests render
 * commands with `@spellbar/api/testing`, which mounts them like the plugin host does, with a
 * mock of the app's host APIs.
 */

import { existsSync } from "node:fs";
import { join } from "node:path";
import { findProject } from "./project";

const CONFIG_FILES = [
  "vitest.config.ts",
  "vitest.config.mts",
  "vitest.config.js",
  "vitest.config.mjs",
];

/** The `test` command. */
export async function testCommand(
  folder: string,
  options: { watch: boolean; filters: string[]; update: boolean },
): Promise<number> {
  const project = findProject(folder);
  const { startVitest } = await import("vitest/node");
  const ownConfig = CONFIG_FILES.some((name) => existsSync(join(project.root, name)));
  const vitest = await startVitest(
    "test",
    options.filters,
    {
      root: project.root,
      run: !options.watch,
      watch: options.watch,
      update: options.update,
      passWithNoTests: true,
      ...(ownConfig
        ? {}
        : {
            config: false,
            include: ["src/**/*.test.{ts,tsx,js,jsx}"],
            environment: "node",
          }),
    },
    // Development builds of React, like `dev`.
    { define: { "process.env.NODE_ENV": '"test"' } },
  );
  if (!options.watch) await vitest.close();
  return Number(process.exitCode ?? 0);
}
