/**
 * `pack`: the plugin package the marketplace and direct installs consume, a `.spellbar` zip of
 * the built plugin: `spellbar.json`, `dist/<command>.js`, `assets/`, and the README, changelog,
 * licence and `metadata/` screenshots for the listing. Its name is `<id>-<version>.spellbar`;
 * its SHA-256 is printed for catalogue entries. Publishing is not part of it.
 */

import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { MANIFEST_FILE, PACKAGE_EXTENSION } from "./brand";
import { buildProject } from "./build";
import { bold, dim, green, report, say } from "./output";
import { findProject, type Project } from "./project";
import { writeZip, type ZipEntry } from "./zip";

/** Top-level files a package carries besides the manifest, when they exist. */
const DOCUMENTS = ["README.md", "CHANGELOG.md", "LICENSE", "LICENSE.md", "LICENSE.txt"];
/** Folders a package carries whole. */
const FOLDERS = ["dist", "assets", "metadata"];

function filesIn(root: string, folder: string): string[] {
  const out: string[] = [];
  const walk = (path: string): void => {
    for (const name of readdirSync(path).sort()) {
      if (name.startsWith(".")) continue;
      const child = join(path, name);
      if (statSync(child).isDirectory()) walk(child);
      // Development source maps stay out of packages.
      else if (!name.endsWith(".map")) out.push(child);
    }
  };
  if (existsSync(join(root, folder))) walk(join(root, folder));
  return out;
}

/** The entries of the package of a built plugin. */
export function packageEntries(root: string): ZipEntry[] {
  const files = [
    join(root, MANIFEST_FILE),
    ...DOCUMENTS.map((name) => join(root, name)).filter((path) => existsSync(path)),
    ...FOLDERS.flatMap((folder) => filesIn(root, folder)),
  ];
  return files.map((file) => ({
    name: relative(root, file).split(sep).join("/"),
    data: readFileSync(file),
  }));
}

/** The package's file name. */
export function packageName(project: Project): string {
  const manifest = project.manifest;
  return `${manifest?.id}-${manifest?.version}${PACKAGE_EXTENSION}`;
}

/** The `pack` command. */
export async function packCommand(
  folder: string,
  options: { out?: string | undefined; build: boolean },
): Promise<number> {
  const project = findProject(folder);
  if (options.build) {
    const result = await buildProject(project);
    report(result.problems, project.root);
    if (!result.ok) return 1;
  } else if (report(project.problems, project.root) > 0) {
    return 1;
  }
  const archive = writeZip(packageEntries(project.root));
  const out = resolve(options.out ?? join(project.root, packageName(project)));
  writeFileSync(out, archive);
  const sha256 = createHash("sha256").update(archive).digest("hex");
  say(
    `${green("✓")} packed ${bold(relative(process.cwd(), out) || out)} (${Math.ceil(archive.length / 1024)} KB)`,
  );
  say(`  ${dim("sha256")} ${sha256}`);
  return 0;
}
