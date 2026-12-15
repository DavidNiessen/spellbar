/**
 * `build`: checks the manifest, bundles every command into `dist/<command>.js` (every
 * template widget into `dist/widgets/<widget>.js` and every AI tool into
 * `dist/tools/<tool>.js`) for production and reports capability hints. The output depends only on the sources, so the
 * marketplace's CI rebuilds the same bytes.
 */

import { existsSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { build as esbuild } from "esbuild";
import { analyse, capabilityProblems } from "./analysis";
import { MANIFEST_FILE } from "./brand";
import { bundleOptions, bundleProblems } from "./bundle";
import { bold, green, type Problem, report, say } from "./output";
import { entryPoints, findProject, type Project, sourceFiles } from "./project";

export interface BuildResult {
  ok: boolean;
  problems: Problem[];
  /** The modules written, by command. */
  outputs: Record<string, string>;
}

/** Builds the plugin for production; prints nothing. */
export async function buildProject(project: Project): Promise<BuildResult> {
  const problems = [...project.problems];
  const { entries, problems: missing } = entryPoints(project);
  problems.push(...missing);
  if (problems.some((problem) => problem.severity === "error") || !project.manifest) {
    return { ok: false, problems, outputs: {} };
  }
  const dist = join(project.root, "dist");
  // Modules of commands that no longer exist must not stay behind.
  rmSync(dist, { recursive: true, force: true });
  try {
    const result = await esbuild(bundleOptions(project.root, entries, { development: false }));
    problems.push(...bundleProblems(result.warnings, "warning", project.root));
  } catch (error) {
    const failure = error as { errors?: Parameters<typeof bundleProblems>[0] };
    problems.push(...bundleProblems(failure.errors ?? [], "error", project.root));
    if (!failure.errors) throw error;
    return { ok: false, problems, outputs: {} };
  }
  problems.push(
    ...capabilityProblems(
      analyse(sourceFiles(project.root)),
      project.manifest.capabilities ?? {},
      join(project.root, MANIFEST_FILE),
      "warning",
    ),
  );
  const outputs: Record<string, string> = {};
  // A plugin with only canvas widgets has nothing to bundle, so esbuild writes no `dist/`.
  for (const name of existsSync(dist) ? readdirSync(dist).sort() : []) {
    if (name.endsWith(".js")) outputs[name.slice(0, -3)] = join(dist, name);
  }
  for (const kind of ["widgets", "tools"]) {
    const folder = join(dist, kind);
    for (const name of existsSync(folder) ? readdirSync(folder).sort() : []) {
      if (name.endsWith(".js")) outputs[`${kind}/${name.slice(0, -3)}`] = join(folder, name);
    }
  }
  return { ok: !problems.some((problem) => problem.severity === "error"), problems, outputs };
}

/** The `build` command. */
export async function buildCommand(folder: string): Promise<number> {
  const project = findProject(folder);
  const result = await buildProject(project);
  report(result.problems, project.root);
  if (!result.ok) return 1;
  const names = Object.keys(result.outputs);
  const widgets = names.filter((name) => name.startsWith("widgets/")).length;
  const tools = names.filter((name) => name.startsWith("tools/")).length;
  const count = names.length - widgets - tools;
  if (names.length === 0) {
    say(
      `${green("✓")} checked ${bold(project.manifest?.name ?? project.root)}: nothing to bundle, its widgets are served from assets/`,
    );
    return 0;
  }
  const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
  const built = [
    count || (!widgets && !tools) ? plural(count, "command") : null,
    widgets ? plural(widgets, "widget") : null,
    tools ? plural(tools, "AI tool") : null,
  ].filter(Boolean);
  say(
    `${green("✓")} built ${bold(project.manifest?.name ?? project.root)}: ${built.join(" and ")} in dist/`,
  );
  return 0;
}
