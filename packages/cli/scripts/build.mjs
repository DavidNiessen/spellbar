// Builds the command line into one ES module, dist/main.js, with its npm dependencies left
// as imports. The plugin manifest's JSON Schema is bundled, so the tool checks manifests
// against the same schema as editors and the app's tests, and so is the theme format of
// `@spellbar/ui` (a workspace package that is not published), so themes are checked with the
// app's own rules.
import { readFile, rm } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const { dependencies } = JSON.parse(await readFile(join(root, "package.json"), "utf8"));
await rm(join(root, "dist"), { recursive: true, force: true });
await build({
  entryPoints: [join(root, "src", "main.ts")],
  outfile: join(root, "dist", "main.js"),
  bundle: true,
  platform: "node",
  format: "esm",
  target: "node22",
  external: Object.keys(dependencies),
  sourcemap: "linked",
  logLevel: "warning",
});
