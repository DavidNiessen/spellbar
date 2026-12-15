// Every check of one plugin folder: the CLI's lint, the type check, the tests, a build done
// twice that must give the same package (and match a committed dist/), assets, static checks,
// licences and the capability diff against the previous version.

import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { capabilityDiff } from "./capabilities.mjs";
import { run } from "./git.mjs";
import { licenseProblems } from "./licenses.mjs";
import { LIMITS, listFiles, staticChecks } from "./static.mjs";

/** Screenshots a listing has: at least one, at most this many. */
export const MAX_SCREENSHOTS = 6;

const sha256 = (data) => createHash("sha256").update(data).digest("hex");

/** The files of `dist/` with their SHA-256, by relative path. */
export function distHashes(root) {
  const dist = join(root, "dist");
  return Object.fromEntries(
    listFiles(dist)
      .filter((file) => !file.endsWith(".map"))
      .map((file) => [file, sha256(readFileSync(join(dist, file)))]),
  );
}

/** The width and height of a PNG, or null. */
export function pngSize(data) {
  const signature = "89504e470d0a1a0a";
  if (data.length < 24 || data.subarray(0, 8).toString("hex") !== signature) return null;
  return { width: data.readUInt32BE(16), height: data.readUInt32BE(20) };
}

/** Problems of a CHANGELOG.md: missing, or without a section for `version`. */
export function changelogProblems(root, version) {
  const add = (message) => ({ severity: "error", file: "CHANGELOG.md", rule: "assets", message });
  const changelog = join(root, "CHANGELOG.md");
  if (!existsSync(changelog)) return [add("missing: list what changed in each version")];
  if (!version) return [];
  const text = readFileSync(changelog, "utf8");
  const heading = new RegExp(`^#{2,3}\\s*\\[?${version.replaceAll(".", "\\.")}\\]?(\\s|$)`, "m");
  return heading.test(text) ? [] : [add(`has no "## ${version}" section`)];
}

/**
 * Problems of the store screenshots in `metadata/`: one to six landscape PNGs, at least
 * 800 px wide, each under the size limit. `what` names what they show ("the plugin in use").
 */
export function screenshotProblems(root, what) {
  const problems = [];
  const add = (file, message) =>
    problems.push({ severity: "error", file, rule: "assets", message });
  const screenshots = listFiles(join(root, "metadata")).filter((file) => /\.png$/i.test(file));
  if (screenshots.length === 0) {
    add("metadata/", `add at least one PNG screenshot of ${what}`);
  }
  if (screenshots.length > MAX_SCREENSHOTS) {
    add(
      "metadata/",
      `${screenshots.length} screenshots; a listing shows at most ${MAX_SCREENSHOTS}`,
    );
  }
  for (const file of screenshots) {
    const path = join(root, "metadata", file);
    const data = readFileSync(path);
    const size = pngSize(data);
    if (!size) {
      add(`metadata/${file}`, "is not a PNG image");
      continue;
    }
    if (data.length > LIMITS.screenshot) {
      add(
        `metadata/${file}`,
        `${Math.ceil(data.length / 1024)} KB; screenshots stay under ${LIMITS.screenshot / 1024 / 1024} MB`,
      );
    }
    const ratio = size.width / size.height;
    if (size.width < 800 || ratio < 1 || ratio > 2.4) {
      add(
        `metadata/${file}`,
        `is ${size.width}×${size.height}; screenshots are landscape (at most 2.4 times as wide as high) and at least 800 px wide`,
      );
    }
  }
  return problems;
}

/** Problems of the listing's assets: changelog, permissions section, screenshots, icon size. */
export function assetProblems(root, manifest) {
  const problems = changelogProblems(root, manifest?.version);
  const add = (severity, file, message) =>
    problems.push({ severity, file, rule: "assets", message });
  const readme = join(root, "README.md");
  const keys = Object.keys(manifest?.capabilities ?? {});
  if (existsSync(readme) && keys.length > 0) {
    const text = readFileSync(readme, "utf8");
    const section = /^##\s+Permissions\s*$([\s\S]*?)(?=^##\s|(?![\s\S]))/m.exec(text);
    if (!section) {
      add(
        "error",
        "README.md",
        "needs a “## Permissions” section that says why each capability is needed",
      );
    } else {
      for (const key of keys) {
        if (!section[1].includes(`\`${key}\``)) {
          add("error", "README.md", `the Permissions section does not explain \`${key}\``);
        }
      }
    }
  }
  problems.push(...screenshotProblems(root, "the plugin in use"));
  if (typeof manifest?.icon === "string" && existsSync(join(root, manifest.icon))) {
    const bytes = statSync(join(root, manifest.icon)).size;
    if (bytes > LIMITS.icon) {
      add(
        "error",
        manifest.icon,
        `${Math.ceil(bytes / 1024)} KB; icons stay under ${LIMITS.icon / 1024} KB`,
      );
    }
  }
  return problems;
}

/** A failed tool run as a problem, with the end of its output. */
function toolProblem(rule, what, result) {
  const output = result.output.trim().split("\n").slice(-40).join("\n");
  return { severity: "error", rule, message: `${what} failed:\n\n\`\`\`\n${output}\n\`\`\`` };
}

/**
 * Checks the plugin at `root`. `cli` runs the plugin tool (`[command, ...args]`); `previous`
 * is the manifest of the version being replaced (null for a new plugin); `requireDist` asks
 * for a committed `dist/` (plugins kept in this repository).
 */
export function checkPlugin({
  id,
  root,
  cli,
  previous,
  requireDist,
  external = null,
  signOffs = {},
  log = () => {},
}) {
  const result = {
    id,
    root,
    version: null,
    previousVersion: previous?.version ?? null,
    isNew: previous === null,
    external,
    sha256: null,
    diff: [],
    problems: [],
  };
  const problems = result.problems;
  const manifestFile = join(root, "spellbar.json");
  if (!existsSync(manifestFile)) {
    problems.push({
      severity: "error",
      file: "spellbar.json",
      rule: "manifest",
      message: "missing",
    });
    return result;
  }
  let manifest;
  try {
    manifest = JSON.parse(readFileSync(manifestFile, "utf8"));
  } catch (error) {
    problems.push({
      severity: "error",
      file: "spellbar.json",
      rule: "manifest",
      message: error.message,
    });
    return result;
  }
  result.version = manifest.version ?? null;
  if (manifest.id !== id) {
    problems.push({
      severity: "error",
      file: "spellbar.json",
      rule: "manifest",
      message: `"id" is ${JSON.stringify(manifest.id)}, but the catalogue lists it as "${id}"`,
    });
  }
  result.diff = capabilityDiff(previous, manifest).map((row) =>
    row.sensitive && signOffs[row.key] ? { ...row, signOff: signOffs[row.key] } : row,
  );
  const tool = (...args) =>
    run(cli[0], [...cli.slice(1), ...args], {
      cwd: root,
      env: { FORCE_COLOR: "0", NO_COLOR: "1" },
    });

  log("lint");
  const lint = tool("lint", root);
  if (!lint.ok) problems.push(toolProblem("lint", "spellbar-plugin lint", lint));

  const pkg = existsSync(join(root, "package.json"))
    ? JSON.parse(readFileSync(join(root, "package.json"), "utf8"))
    : null;
  if (existsSync(join(root, "tsconfig.json"))) {
    log("typecheck");
    const tsc = run("pnpm", ["exec", "tsc", "-p", "tsconfig.json", "--noEmit"], { cwd: root });
    if (!tsc.ok) problems.push(toolProblem("typecheck", "tsc", tsc));
  } else if (pkg) {
    problems.push({
      severity: "error",
      file: "tsconfig.json",
      rule: "typecheck",
      message: "missing",
    });
  }

  const tests = listFiles(join(root, "src")).filter((file) => /\.(test|spec)\.[jt]sx?$/.test(file));
  if (tests.length === 0) {
    problems.push({
      severity: "error",
      file: "src/",
      rule: "tests",
      message: "no tests: add src/<command>.test.tsx",
    });
  } else {
    log("test");
    const test = tool("test", "--root", root);
    if (!test.ok) problems.push(toolProblem("tests", "spellbar-plugin test", test));
  }

  log("reproducible build");
  const committed = distHashes(root);
  const hadDist = Object.keys(committed).length > 0;
  const scratch = mkdtempSync(join(tmpdir(), "spellbar-check-"));
  try {
    const first = tool("pack", root, "--out", join(scratch, "first.spellbar"));
    const firstDist = distHashes(root);
    const second = first.ok ? tool("pack", root, "--out", join(scratch, "second.spellbar")) : first;
    if (!first.ok || !second.ok) {
      problems.push(toolProblem("build", "spellbar-plugin pack", first.ok ? second : first));
    } else {
      const a = readFileSync(join(scratch, "first.spellbar"));
      const b = readFileSync(join(scratch, "second.spellbar"));
      result.sha256 = sha256(a);
      if (
        sha256(a) !== sha256(b) ||
        JSON.stringify(firstDist) !== JSON.stringify(distHashes(root))
      ) {
        problems.push({
          severity: "error",
          rule: "reproducible",
          message:
            "two builds of the same source gave different packages: remove timestamps, random values and absolute paths from the build",
        });
      }
      if (a.length > LIMITS.package) {
        problems.push({
          severity: "error",
          rule: "size",
          message: `the package is ${Math.ceil(a.length / 1024)} KB; packages stay under ${LIMITS.package / 1024 / 1024} MB`,
        });
      }
      for (const file of Object.keys(firstDist)) {
        const bytes = statSync(join(root, "dist", file)).size;
        if (bytes > LIMITS.bundle) {
          problems.push({
            severity: "error",
            file: `dist/${file}`,
            rule: "size",
            message: `${Math.ceil(bytes / 1024)} KB; a built module stays under ${LIMITS.bundle / 1024} KB`,
          });
        }
      }
      if (hadDist && JSON.stringify(committed) !== JSON.stringify(firstDist)) {
        problems.push({
          severity: "error",
          file: "dist/",
          rule: "reproducible",
          message:
            "the committed dist/ is not what src/ builds to: run spellbar-plugin build and commit dist/",
        });
      } else if (!hadDist && requireDist) {
        problems.push({
          severity: "error",
          file: "dist/",
          rule: "reproducible",
          message:
            "missing: run spellbar-plugin build and commit dist/ (CI checks that it matches src/)",
        });
      }
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }

  log("static checks");
  problems.push(...staticChecks(root, manifest, signOffs));
  problems.push(...assetProblems(root, manifest));
  problems.push(...licenseProblems(root, manifest, { external: external !== null }));
  return result;
}
