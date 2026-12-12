/** A plugin folder: its manifest, the sources of its commands and what they build to. */

import { existsSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { MANIFEST_FILE } from "./brand";
import { type Manifest, readManifest } from "./manifest";
import { type Problem, UsageError } from "./output";

/** The file extensions a command's source may have, in the order they are looked for. */
export const SOURCE_EXTENSIONS = ["tsx", "ts", "jsx", "js"] as const;

export interface Project {
  /** The plugin folder. */
  root: string;
  manifest: Manifest | null;
  /** Problems of the manifest. */
  problems: Problem[];
}

/**
 * The plugin at `folder`, or the nearest folder above it with a manifest. Fails when there
 * is none.
 */
export function findProject(folder = "."): Project {
  let current = resolve(folder);
  for (;;) {
    if (existsSync(join(current, MANIFEST_FILE))) {
      const { manifest, problems } = readManifest(current);
      return { root: current, manifest, problems };
    }
    const parent = dirname(current);
    if (parent === current) {
      throw new UsageError(`no ${MANIFEST_FILE} in ${resolve(folder)} or a folder above it`);
    }
    current = parent;
  }
}

/** The source file of a command: `src/<name>.tsx`, `.ts`, `.jsx` or `.js`. */
export function commandSource(root: string, name: string): string | null {
  for (const extension of SOURCE_EXTENSIONS) {
    const path = join(root, "src", `${name}.${extension}`);
    if (existsSync(path)) return path;
  }
  return null;
}

/** The source file of a template widget: `src/widgets/<name>.tsx` and so on. */
export function widgetSource(root: string, name: string): string | null {
  return commandSource(root, `widgets/${name}`);
}

/**
 * The entry points of every command (`<name>`) and template widget (`widgets/<name>`), or a
 * problem per one without a source.
 */
export function entryPoints(project: Project): {
  entries: Record<string, string>;
  problems: Problem[];
} {
  const entries: Record<string, string> = {};
  const problems: Problem[] = [];
  (project.manifest?.commands ?? []).forEach((command, index) => {
    if (typeof command?.name !== "string") return;
    const source = commandSource(project.root, command.name);
    if (source) entries[command.name] = source;
    else {
      problems.push({
        severity: "error",
        file: join(project.root, MANIFEST_FILE),
        path: `commands[${index}]`,
        rule: "source",
        message: `no src/${command.name}.tsx or src/${command.name}.ts for this command`,
      });
    }
  });
  (project.manifest?.widgets ?? []).forEach((widget, index) => {
    if (typeof widget?.name !== "string" || widget.kind === "canvas") return;
    const source = widgetSource(project.root, widget.name);
    if (source) entries[`widgets/${widget.name}`] = source;
    else {
      problems.push({
        severity: "error",
        file: join(project.root, MANIFEST_FILE),
        path: `widgets[${index}]`,
        rule: "source",
        message: `no src/widgets/${widget.name}.tsx or src/widgets/${widget.name}.ts for this widget`,
      });
    }
  });
  return { entries, problems };
}

/** Every source file of the plugin under `src/`, tests left out unless asked for. */
export function sourceFiles(root: string, { tests = false } = {}): string[] {
  const files: string[] = [];
  const walk = (folder: string): void => {
    let names: string[];
    try {
      names = readdirSync(folder);
    } catch {
      return;
    }
    for (const name of names.sort()) {
      if (name === "node_modules" || name.startsWith(".")) continue;
      const path = join(folder, name);
      if (statSync(path).isDirectory()) walk(path);
      else if (/\.(tsx?|jsx?|mjs)$/.test(name) && !name.endsWith(".d.ts")) {
        if (tests || !/\.(test|spec)\.[jt]sx?$/.test(name)) files.push(path);
      }
    }
  };
  walk(join(root, "src"));
  return files;
}
