/**
 * Bundling with esbuild: every command's source becomes `dist/<command>.js`, one ES module
 * whose default export the plugin host calls. `@spellbar/api`, `react` and
 * `react/jsx-runtime` stay imports, because the host provides them; npm packages written in
 * plain JavaScript are bundled; Node's built-in modules do not exist in plugins and fail the
 * build with a hint.
 */

import { builtinModules } from "node:module";
import { join } from "node:path";
import type { BuildOptions, Message, Plugin } from "esbuild";
import { CLI_PACKAGE, MANIFEST_FILE, PROVIDED_MODULES } from "./brand";
import type { Problem } from "./output";

const builtins = new Set(builtinModules.flatMap((name) => [name, `node:${name}`]));

/** The SDK replacement to suggest for a Node module. */
const replacements: Record<string, string> = {
  fs: "LocalStorage or Cache for the plugin's own data",
  "fs/promises": "LocalStorage or Cache for the plugin's own data",
  http: "fetch, with the host in the manifest's network capability",
  https: "fetch, with the host in the manifest's network capability",
  child_process: "a shell capability (not available yet)",
  crypto: "a pure JavaScript package",
  path: "string functions or a pure JavaScript package",
  os: "environment",
};

/** Whether `specifier` names a Node built-in module. */
export function isNodeBuiltin(specifier: string): boolean {
  return builtins.has(specifier) || builtins.has(specifier.split("/")[0] ?? "");
}

/** Refuses imports of Node's built-in modules with a hint. */
export const noNodeBuiltins: Plugin = {
  name: "no-node-builtins",
  setup(build) {
    build.onResolve({ filter: /.*/ }, (args) => {
      if (args.kind === "entry-point" || !isNodeBuiltin(args.path)) return undefined;
      const bare = args.path.replace(/^node:/, "");
      const instead = replacements[bare] ?? replacements[bare.split("/")[0] ?? ""];
      return {
        errors: [
          {
            text: `"${args.path}" is a Node module, and plugins do not run in Node${
              instead ? `: use ${instead}` : ""
            }`,
          },
        ],
      };
    });
  },
};

/** What production and development builds share. */
export function bundleOptions(
  root: string,
  entries: Record<string, string>,
  { development }: { development: boolean },
): BuildOptions {
  return {
    entryPoints: entries,
    absWorkingDir: root,
    outdir: join(root, "dist"),
    bundle: true,
    format: "esm",
    platform: "neutral",
    // Packages written for browsers or Node publish their ES module under `module`.
    mainFields: ["module", "main"],
    target: "es2023",
    jsx: "automatic",
    external: [...PROVIDED_MODULES],
    // Plugin code stays readable: reviewers read what runs.
    minify: false,
    legalComments: "inline",
    charset: "utf8",
    // Development builds point log stack traces back at the sources.
    sourcemap: development ? "external" : false,
    sourcesContent: false,
    define: {
      "process.env.NODE_ENV": development ? '"development"' : '"production"',
    },
    banner: { js: `// Built from src/ by ${CLI_PACKAGE}; do not edit.` },
    plugins: [noNodeBuiltins],
    logLevel: "silent",
    metafile: true,
  };
}

/** esbuild's messages as problems. */
export function bundleProblems(
  messages: Message[],
  severity: Problem["severity"],
  root: string,
): Problem[] {
  return messages.map((message) => ({
    severity,
    file: message.location ? join(root, message.location.file) : join(root, MANIFEST_FILE),
    ...(message.location
      ? { line: message.location.line, column: message.location.column + 1 }
      : {}),
    rule: "bundle",
    message: message.text,
  }));
}
