/**
 * How the UI shows file system paths: a path in the user's home folder starts with `~`
 * (`~/Documents/plan.md`), like the bar's file results. Only the text on screen changes;
 * copy actions, tooltips and anything sent back to the main process keep the full path.
 *
 * The home folder comes from the main process (`window.__SPELLBAR__.home`); outside the app
 * (tests, the browser development server) it is the `home` query parameter, or none.
 */

let override: string | null | undefined;

/** The user's home folder, `null` when it is not known. */
export function homeDir(): string | null {
  if (override !== undefined) return override;
  const injected = typeof window === "undefined" ? undefined : window.__SPELLBAR__;
  if (injected) return injected.home ?? null;
  if (typeof window === "undefined") return null;
  return new URLSearchParams(window.location.search).get("home");
}

/** Sets the home folder for tests; `undefined` goes back to the injected one. */
export function setHomeDirForTests(home: string | null | undefined): void {
  override = home;
}

/**
 * `path` for display: `~` for the home folder itself, `~/rest` (`~\rest` on Windows) for a
 * path inside it, anything else as it is. Windows paths compare without regard to case and
 * with either slash.
 */
export function displayPath(path: string, home: string | null = homeDir()): string {
  if (!home || !path) return path;
  const trimmedHome = home.replace(/[\\/]+$/, "");
  if (!trimmedHome) return path;
  const windows = /^[a-zA-Z]:[\\/]/.test(trimmedHome) || trimmedHome.startsWith("\\\\");
  const same = windows
    ? (a: string, b: string) =>
        a.replaceAll("/", "\\").toLowerCase() === b.replaceAll("/", "\\").toLowerCase()
    : (a: string, b: string) => a === b;
  if (same(path, trimmedHome)) return "~";
  const head = path.slice(0, trimmedHome.length);
  const separator = path.charAt(trimmedHome.length);
  const isSeparator = separator === "/" || (windows && separator === "\\");
  if (!isSeparator || !same(head, trimmedHome)) return path;
  return `~${path.slice(trimmedHome.length)}`;
}
