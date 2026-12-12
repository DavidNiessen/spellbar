// Builds a plugin's commands from TypeScript until `@glinto/cli` exists: every
// `src/<command>.ts(x)` of a command in `glinto.json` becomes `dist/<command>.js`, an ES
// module with `@glinto/api`, `react` and `react/jsx-runtime` left as imports the plugin host
// provides.
//
//   node packages/api/scripts/build-plugin.mjs examples/plugins/hello [more folders…]
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { build } from "esbuild";

const folders = process.argv.slice(2);
if (folders.length === 0) {
  process.stderr.write("usage: build-plugin.mjs <plugin folder>…\n");
  process.exit(2);
}

for (const folder of folders.map((path) => resolve(path))) {
  const manifest = JSON.parse(readFileSync(join(folder, "glinto.json"), "utf8"));
  const entryPoints = {};
  for (const command of manifest.commands ?? []) {
    const source = ["tsx", "ts", "jsx", "js"]
      .map((extension) => join(folder, "src", `${command.name}.${extension}`))
      .find((path) => existsSync(path));
    if (!source) {
      process.stderr.write(`${folder}: no src/${command.name}.tsx or .ts\n`);
      process.exit(1);
    }
    entryPoints[command.name] = source;
  }
  await build({
    entryPoints,
    absWorkingDir: folder,
    outdir: join(folder, "dist"),
    bundle: true,
    format: "esm",
    platform: "neutral",
    target: "es2022",
    jsx: "automatic",
    external: ["@glinto/api", "react", "react/jsx-runtime"],
    // Plugin code stays readable: reviewers read what runs.
    minify: false,
    legalComments: "inline",
    banner: { js: "// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit." },
    logLevel: "warning",
  });
  process.stdout.write(`built ${Object.keys(entryPoints).length} commands of ${manifest.id}\n`);
}
