/**
 * Terminal output: colours when the stream is a terminal (and `NO_COLOR` is not set), and
 * the problem format every command uses, `file:line:column  rule  message`.
 */

import { relative } from "node:path";

const useColor = (stream: NodeJS.WriteStream): boolean =>
  Boolean(stream.isTTY) && !process.env.NO_COLOR && process.env.TERM !== "dumb";

const paint =
  (open: number, close: number) =>
  (text: string, stream: NodeJS.WriteStream = process.stdout): string =>
    useColor(stream) ? `\u001b[${open}m${text}\u001b[${close}m` : text;

export const bold = paint(1, 22);
export const dim = paint(2, 22);
export const red = paint(31, 39);
export const green = paint(32, 39);
export const yellow = paint(33, 39);
export const blue = paint(34, 39);
export const cyan = paint(36, 39);

/** How bad a problem is: errors fail the command, warnings do not. */
export type Severity = "error" | "warning";

/** A problem found in a plugin. */
export interface Problem {
  severity: Severity;
  /** The file, absolute or relative to the plugin. */
  file: string;
  /** For manifest problems: the path of the value, like `commands[1].mode`. */
  path?: string;
  line?: number;
  column?: number;
  /** A short name of the check, like `manifest` or `capability`. */
  rule: string;
  message: string;
}

/** Writes a line to standard output. */
export function say(text = ""): void {
  process.stdout.write(`${text}\n`);
}

/** Writes a line to standard error. */
export function warn(text: string): void {
  process.stderr.write(`${text}\n`);
}

/** Formats a problem as one line, its file relative to `root`. */
export function formatProblem(problem: Problem, root: string): string {
  const file = relative(root, problem.file) || problem.file;
  let where = file;
  if (problem.path) where += `: ${problem.path}`;
  else if (problem.line !== undefined) {
    where += `:${problem.line}${problem.column !== undefined ? `:${problem.column}` : ""}`;
  }
  const label = problem.severity === "error" ? red("error") : yellow("warning");
  return `${label} ${bold(where)} ${dim(`[${problem.rule}]`)} ${problem.message}`;
}

/** Prints problems, errors first, and a summary; returns the number of errors. */
export function report(problems: Problem[], root: string): number {
  const sorted = [...problems].sort(
    (a, b) =>
      Number(a.severity === "warning") - Number(b.severity === "warning") ||
      a.file.localeCompare(b.file) ||
      (a.line ?? 0) - (b.line ?? 0),
  );
  for (const problem of sorted) warn(formatProblem(problem, root));
  const errors = problems.filter((problem) => problem.severity === "error").length;
  const warnings = problems.length - errors;
  if (problems.length > 0) {
    warn(
      `${errors} ${errors === 1 ? "error" : "errors"}, ${warnings} ${warnings === 1 ? "warning" : "warnings"}`,
    );
  }
  return errors;
}

/** An error the user can fix, printed without a stack. */
export class UsageError extends Error {}
