/**
 * `lint`: everything the marketplace's review checks before a person looks: the manifest,
 * Biome's rules and formatting, and checks of its own (icon size, README, imports a plugin
 * cannot use, `eval`, web requests to hosts the manifest does not declare, APIs used without
 * their capability).
 */

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { extname, join } from "node:path";
import { analyse, capabilityProblems, codeProblems } from "./analysis";
import { MANIFEST_FILE } from "./brand";
import { bold, green, type Problem, report, say, warn } from "./output";
import { pngSize } from "./png";
import { canvasScripts, entryPoints, findProject, type Project, sourceFiles } from "./project";

/** The size marketplace icons have. */
export const ICON_SIZE = 512;

/** The checks of this tool, without Biome. */
export function checkProject(project: Project): Problem[] {
  const problems = [...project.problems];
  const manifestFile = join(project.root, MANIFEST_FILE);
  problems.push(...entryPoints(project).problems);
  const icon = project.manifest?.icon;
  if (typeof icon !== "string") {
    problems.push({
      severity: "warning",
      file: manifestFile,
      path: "icon",
      rule: "icon",
      message: `no icon: the bar shows a generic one, and the marketplace needs a ${ICON_SIZE}×${ICON_SIZE} PNG`,
    });
  } else if (extname(icon).toLowerCase() === ".png" && existsSync(join(project.root, icon))) {
    const size = pngSize(readFileSync(join(project.root, icon)));
    const file = join(project.root, icon);
    if (!size) {
      problems.push({ severity: "error", file, rule: "icon", message: "is not a PNG image" });
    } else if (size.width !== size.height || size.width < 256) {
      problems.push({
        severity: "error",
        file,
        rule: "icon",
        message: `is ${size.width}×${size.height}; icons are square and at least 256×256 (${ICON_SIZE}×${ICON_SIZE} is best)`,
      });
    } else if (size.width !== ICON_SIZE) {
      problems.push({
        severity: "warning",
        file,
        rule: "icon",
        message: `is ${size.width}×${size.height}; ${ICON_SIZE}×${ICON_SIZE} looks sharpest everywhere`,
      });
    }
  }
  if (!existsSync(join(project.root, "README.md"))) {
    problems.push({
      severity: "error",
      file: join(project.root, "README.md"),
      rule: "readme",
      message: "missing: say what the plugin does, its commands and the permissions it asks for",
    });
  }
  const usage = analyse([
    ...sourceFiles(project.root, { tests: false }),
    ...canvasScripts(project),
  ]);
  problems.push(...codeProblems(usage));
  if (project.manifest) {
    problems.push(
      ...capabilityProblems(usage, project.manifest.capabilities ?? {}, manifestFile, "error"),
    );
  }
  return problems;
}

/** Runs Biome's `check` on the plugin; returns whether it passed. */
export function runBiome(root: string, { fix }: { fix: boolean }): boolean {
  const require = createRequire(import.meta.url);
  let biome: string;
  try {
    biome = require.resolve("@biomejs/biome/bin/biome");
  } catch {
    warn("Biome is not installed; skipping its rules");
    return true;
  }
  const paths = ["src", MANIFEST_FILE].filter((path) => existsSync(join(root, path)));
  const result = spawnSync(
    process.execPath,
    [biome, "check", ...(fix ? ["--write"] : []), "--no-errors-on-unmatched", ...paths],
    { cwd: root, stdio: "inherit" },
  );
  return result.status === 0;
}

/** The `lint` command. */
export function lintCommand(folder: string, options: { fix: boolean; biome: boolean }): number {
  const project = findProject(folder);
  const errors = report(checkProject(project), project.root);
  const biomePassed = options.biome ? runBiome(project.root, options) : true;
  if (errors > 0 || !biomePassed) return 1;
  say(`${green("✓")} ${bold(project.manifest?.name ?? project.root)} passes every check`);
  return 0;
}
