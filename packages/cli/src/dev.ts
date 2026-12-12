/**
 * `dev`: builds the plugin with source maps whenever a file changes and loads it into the
 * running app as a development plugin. After each rebuild the app reloads that plugin alone:
 * an open view of it renders again in place (or the bar goes back with a toast when it
 * cannot), and what the plugin logs appears here with stack traces pointing at the sources.
 */

import { type FSWatcher, watch } from "node:fs";
import { join } from "node:path";
import { type BuildContext, context, type Plugin } from "esbuild";
import { MANIFEST_FILE, PRODUCT } from "./brand";
import { bundleOptions, bundleProblems } from "./bundle";
import {
  controlEndpoint,
  DevSession,
  type DevStatus,
  NotRunningError,
  type PluginLog,
} from "./control";
import { readManifest } from "./manifest";
import { blue, bold, cyan, dim, green, red, report, say, yellow } from "./output";
import { entryPoints, findProject, type Project } from "./project";
import { SourceMaps } from "./sourcemap";

const RETRY_MS = 1000;
const DEBOUNCE_MS = 100;

const time = (): string => dim(new Date().toLocaleTimeString([], { hour12: false }));

/** Prints what the app loaded. */
export function describeStatus(status: DevStatus, reloaded: boolean): string[] {
  if (!status.plugin) {
    return [
      `${time()} ${red("✗")} ${PRODUCT} cannot load the plugin:`,
      ...status.problems.map((problem) => `    ${problem}`),
    ];
  }
  const { name, version, commands } = status.plugin;
  if (!reloaded) {
    return [
      `${time()} ${green("●")} ${bold(name)} ${dim(version)} is loaded in ${PRODUCT}: ${commands
        .map((command) => `“${command.title}”`)
        .join(", ")}`,
    ];
  }
  const views: string[] = [];
  if (status.rendered > 0) {
    views.push(
      `${status.rendered} open ${status.rendered === 1 ? "view" : "views"} rendered again`,
    );
  }
  if (status.closed > 0) {
    views.push(`${status.closed} ${status.closed === 1 ? "view" : "views"} closed`);
  }
  return [
    `${time()} ${green("↻")} reloaded ${bold(name)}${views.length ? dim(` (${views.join(", ")})`) : ""}`,
  ];
}

/** Formats a log line of the plugin. */
export function describeLog(log: PluginLog, maps: SourceMaps): string {
  const message = maps.rewrite(log.message);
  // Frames inside the preloaded SDK say nothing about the plugin's code.
  const [first = "", ...rest] = message
    .split("\n")
    .filter((line) => !/^\s*at .*\(eval_script:\d+:\d+\)\s*$/.test(line));
  const label =
    log.level === "error"
      ? red("error")
      : log.level === "warn"
        ? yellow("warn ")
        : log.level === "debug"
          ? dim("debug")
          : blue(log.level.padEnd(5));
  return [`${time()} ${label} ${first}`, ...rest.map((line) => `      ${dim(line)}`)].join("\n");
}

interface DevOptions {
  /** The control socket; by default the current user's. */
  socket?: string | undefined;
}

/** The `dev` command; runs until interrupted. */
export async function devCommand(folder: string, options: DevOptions): Promise<number> {
  let project = findProject(folder);
  const root = project.root;
  const endpoint = options.socket ?? controlEndpoint();
  const maps = new SourceMaps(root);
  let session: DevSession | null = null;
  let connecting = false;
  let waitingShown = false;
  let built = false;
  let stopped = false;
  let builder: BuildContext | null = null;
  let entriesKey = "";

  const connect = async (): Promise<void> => {
    if (session || connecting || stopped) return;
    connecting = true;
    try {
      const opened = await DevSession.open(endpoint, root);
      session = opened.session;
      waitingShown = false;
      for (const line of describeStatus(opened.status, false)) say(line);
      opened.session.onStatus = (status) => {
        for (const line of describeStatus(status, true)) say(line);
      };
      opened.session.onLog = (log) => say(describeLog(log, maps));
      opened.session.onClose = () => {
        session = null;
        if (stopped) return;
        say(`${time()} ${yellow("●")} ${PRODUCT} quit; waiting for it to start again`);
        setTimeout(() => void connect(), RETRY_MS);
      };
    } catch (error) {
      if (!(error instanceof NotRunningError)) {
        say(`${time()} ${red("✗")} ${(error as Error).message}`);
        stopped = true;
        process.exitCode = 1;
        await builder?.dispose();
        return;
      }
      if (!waitingShown) {
        say(`${time()} ${dim(`waiting for ${PRODUCT} to start (${endpoint})`)}`);
        waitingShown = true;
      }
      setTimeout(() => void connect(), RETRY_MS);
    } finally {
      connecting = false;
    }
  };

  const reloadPlugin: Plugin = {
    name: "reload-plugin",
    setup(build) {
      let started = 0;
      build.onStart(() => {
        started = Date.now();
      });
      build.onEnd((result) => {
        const problems = [
          ...bundleProblems(result.errors, "error", root),
          ...bundleProblems(result.warnings, "warning", root),
        ];
        if (problems.length > 0) report(problems, root);
        if (result.errors.length > 0) {
          say(`${time()} ${red("✗")} build failed; fix the errors and save again`);
          return;
        }
        maps.clear();
        say(`${time()} ${cyan("⚙")} built in ${Date.now() - started} ms`);
        if (!built) {
          built = true;
          void connect();
        } else {
          session?.reload();
        }
      });
    },
  };

  const startBuilder = async (current: Project): Promise<void> => {
    const { entries, problems } = entryPoints(current);
    report([...current.problems, ...problems], root);
    entriesKey = JSON.stringify(entries);
    await builder?.dispose();
    const base = bundleOptions(root, entries, { development: true });
    builder = await context({ ...base, plugins: [...(base.plugins ?? []), reloadPlugin] });
    await builder.watch();
  };

  await startBuilder(project);

  // The manifest and assets are not part of the bundle: a change to them reloads too, and
  // new or removed commands change what is built.
  let timer: NodeJS.Timeout | undefined;
  const watchers: FSWatcher[] = [];
  const onChange = (): void => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      const { manifest, problems } = readManifest(root);
      project = { root, manifest, problems };
      const { entries } = entryPoints(project);
      if (JSON.stringify(entries) !== entriesKey) {
        void startBuilder(project);
      } else {
        report(problems, root);
        session?.reload();
      }
    }, DEBOUNCE_MS);
  };
  watchers.push(watch(join(root, MANIFEST_FILE), onChange));
  try {
    watchers.push(watch(join(root, "assets"), { recursive: true }, onChange));
  } catch {
    // No assets folder.
  }

  say(dim(`watching ${root}; press Ctrl+C to stop`));
  await new Promise<void>((resolve) => {
    const stop = (): void => {
      stopped = true;
      for (const watcher of watchers) watcher.close();
      clearTimeout(timer);
      session?.close();
      void (builder?.dispose() ?? Promise.resolve()).then(() => resolve());
    };
    process.once("SIGINT", stop);
    process.once("SIGTERM", stop);
    const poll = setInterval(() => {
      if (stopped) {
        clearInterval(poll);
        resolve();
      }
    }, 200);
  });
  return Number(process.exitCode ?? 0);
}
