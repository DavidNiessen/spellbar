/**
 * Themes (EXT-10) for marketplaces: checking a theme file or folder with the app's rules, and
 * the catalogue entry of a theme.
 *
 *   spellbar-plugin theme check [file or folder]
 *
 * A theme folder holds `theme.json` (`schemas/theme.v1.json`), a `README.md` and store
 * screenshots in `metadata/`. Errors (shape, bounds, text below WCAG AA) keep a theme out of a
 * marketplace and the app refuses to install it; warnings (hints and accents below 3:1) are
 * shown for the author to decide.
 */

import { existsSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { readTheme, type ThemeFile, themeAppearances } from "@spellbar/ui/theme";
import Ajv2020 from "ajv/dist/2020.js";
import themeSchema from "../../../schemas/theme.v1.json" with { type: "json" };
import { valuePath } from "./manifest";
import { green, type Problem, report, say } from "./output";

/** A theme's file name in its folder. */
export const THEME_FILE = "theme.json";

const ajv = new Ajv2020({ allErrors: true, strict: false });
const validateSchema = ajv.compile(themeSchema);

/** What checking a theme found. */
export interface ThemeCheck {
  theme: ThemeFile | null;
  /** The file's text, when it could be read. */
  text: string | null;
  problems: Problem[];
}

/** Checks the theme file `file` against the schema and the app's rules. */
export function checkThemeFile(file: string): ThemeCheck {
  if (!existsSync(file)) {
    return {
      theme: null,
      text: null,
      problems: [{ severity: "error", file, rule: "theme", message: `no ${THEME_FILE}` }],
    };
  }
  const text = readFileSync(file, "utf8");
  const problems: Problem[] = [];
  let value: unknown = null;
  try {
    value = JSON.parse(text);
  } catch {
    // readTheme names the syntax problem.
  }
  if (value !== null && !validateSchema(value)) {
    for (const error of validateSchema.errors ?? []) {
      problems.push({
        severity: "error",
        file,
        path: valuePath(error.instancePath),
        rule: "schema",
        message:
          error.keyword === "additionalProperties"
            ? `unknown key "${(error.params as { additionalProperty: string }).additionalProperty}"`
            : (error.message ?? "is not valid"),
      });
    }
  }
  // The schema names shape problems the way editors do; the app's rules add contrast.
  const { theme, problems: found } = readTheme(text);
  if (problems.length === 0) {
    for (const problem of found) {
      problems.push({
        severity: problem.severity,
        file,
        ...(problem.path ? { path: problem.path } : {}),
        rule:
          problem.path.startsWith("colors.") && problem.message.includes(":1")
            ? "contrast"
            : "theme",
        message: problem.message,
      });
    }
  }
  return { theme: problems.some((p) => p.severity === "error") ? null : theme, text, problems };
}

/** Checks the theme in `folder` (its `theme.json`), and that its ID is `id` when given. */
export function checkThemeFolder(folder: string, id?: string): ThemeCheck {
  const file = join(folder, THEME_FILE);
  const checked = checkThemeFile(file);
  if (id !== undefined && checked.theme && checked.theme.id !== id) {
    checked.problems.push({
      severity: "error",
      file,
      path: "id",
      rule: "theme",
      message: `is ${checked.theme.id}, but the marketplace lists ${id}`,
    });
    checked.theme = null;
  }
  return checked;
}

/** The colors the store's cards show: panel, text, accent and selection per appearance. */
export function themeSwatches(theme: ThemeFile): string[][] {
  return themeAppearances(theme).map((appearance) => {
    const palette = theme.colors[appearance] ?? {};
    return [
      palette.panel ?? "",
      palette.text ?? "",
      palette.accent ?? "",
      palette.selection ?? palette.text ?? "",
    ];
  });
}

/** The `theme check` command: a theme file or a folder with one. */
export function themeCheckCommand(path: string): number {
  const target = resolve(path);
  const folder = existsSync(target) && statSync(target).isDirectory();
  const { theme, problems } = folder ? checkThemeFolder(target) : checkThemeFile(target);
  const errors = report(problems, folder ? target : resolve(target, ".."));
  if (errors > 0 || !theme) return 1;
  const warnings = problems.length;
  say(
    `${green("✓")} ${theme.name} ${theme.version} (${themeAppearances(theme).join(" and ")})${
      warnings ? `, ${warnings} warning${warnings === 1 ? "" : "s"}` : ""
    }`,
  );
  return 0;
}
