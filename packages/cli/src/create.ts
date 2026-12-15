/**
 * `create`: a new plugin folder from a template, asking for what the flags leave out when
 * the terminal is interactive.
 */

import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { MANIFEST_FILE, PRODUCT, SDK_PACKAGE } from "./brand";
import { checkManifest } from "./manifest";
import { bold, cyan, dim, green, say, UsageError } from "./output";
import {
  commandName,
  isWidgetTemplate,
  type PluginSpec,
  pluginFiles,
  pluginId,
  slugify,
  TEMPLATE_DESCRIPTIONS,
  TEMPLATES,
  type Template,
} from "./templates";
import { VERSION } from "./version";

export interface CreateOptions {
  folder?: string | undefined;
  name?: string | undefined;
  id?: string | undefined;
  description?: string | undefined;
  author?: string | undefined;
  template?: string | undefined;
  title?: string | undefined;
  /** npm version specs of the SDK and this tool in the new package.json. */
  sdk?: string | undefined;
  cli?: string | undefined;
  /** Never ask; take defaults. */
  yes: boolean;
}

const DEFAULT_TITLES: Record<Template, string> = {
  list: "Search Fruit",
  detail: "Show Details",
  form: "Create Note",
  "no-view": "Say Hello",
  background: "Count Runs",
  tray: "Counter",
  widget: "Fruit Basket",
  "canvas-widget": "Bouncing Ball",
  "ai-tool": "Count Text",
};

/** Asks questions on the terminal. */
interface Asker {
  ask(question: string, fallback: string): Promise<string>;
  choose<T extends string>(
    question: string,
    choices: readonly T[],
    describe: (choice: T) => string,
  ): Promise<T>;
  close(): void;
}

function terminalAsker(): Asker {
  const lines = createInterface({ input: process.stdin, output: process.stdout });
  return {
    async ask(question, fallback) {
      const answer = await lines.question(`${cyan("?")} ${question} ${dim(`(${fallback})`)} `);
      return answer.trim() || fallback;
    },
    async choose(question, choices, describe) {
      say(`${cyan("?")} ${question}`);
      choices.forEach((choice, index) => {
        say(`  ${bold(String(index + 1))}. ${choice} ${dim(`— ${describe(choice)}`)}`);
      });
      for (;;) {
        const answer = (await lines.question(`  ${dim(`1–${choices.length}`)} `)).trim();
        const picked = choices[Number(answer) - 1] ?? choices.find((choice) => choice === answer);
        if (answer === "") return choices[0] as (typeof choices)[number];
        if (picked) return picked;
      }
    },
    close: () => lines.close(),
  };
}

/** Words written in capitals in a name: "AI Tool", not "Ai Tool". */
const ACRONYMS = new Set([
  "ai",
  "api",
  "ui",
  "ux",
  "url",
  "id",
  "css",
  "html",
  "json",
  "csv",
  "pdf",
  "sql",
  "ssh",
  "http",
  "dns",
  "ip",
  "llm",
  "mcp",
  "os",
  "cli",
  "gpu",
  "cpu",
  "vpn",
]);

/**
 * The plugin name a folder suggests: `weather-radar` → "Weather Radar", `ai-tool` → "AI Tool";
 * "My Plugin" without a folder or for one with no letters or digits in its name.
 */
export function nameFromFolder(folder: string | undefined): string {
  const words = (folder ? basename(resolve(folder)) : "")
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean)
    .map((word) =>
      ACRONYMS.has(word.toLowerCase())
        ? word.toUpperCase()
        : word[0]?.toUpperCase() + word.slice(1),
    );
  return words.length > 0 ? words.join(" ") : "My Plugin";
}

/** Fills in what the options leave out, asking when `asker` is given. */
export async function resolveSpec(
  options: CreateOptions,
  asker: Asker | null,
): Promise<PluginSpec> {
  const ask = async (
    value: string | undefined,
    question: string,
    fallback: string,
  ): Promise<string> => value ?? (asker ? asker.ask(question, fallback) : fallback);
  const name = await ask(options.name, "Plugin name:", nameFromFolder(options.folder));
  const description = await ask(options.description, "What does it do?", `${name} for ${PRODUCT}.`);
  const author = await ask(options.author, "Author (your name or organisation):", "me");
  let template: Template;
  if (options.template !== undefined) {
    if (!(TEMPLATES as readonly string[]).includes(options.template)) {
      throw new UsageError(
        `unknown template "${options.template}"; choose one of ${TEMPLATES.join(", ")}`,
      );
    }
    template = options.template as Template;
  } else {
    template = asker
      ? await asker.choose("Template:", TEMPLATES, (choice) => TEMPLATE_DESCRIPTIONS[choice])
      : "list";
  }
  const commandTitle = await ask(
    options.title,
    isWidgetTemplate(template)
      ? "Title of its widget:"
      : template === "ai-tool"
        ? "Title of its tool:"
        : "Title of its first command:",
    DEFAULT_TITLES[template],
  );
  const id = options.id ?? pluginId(author, name);
  return {
    id,
    name,
    description,
    author,
    template,
    commandTitle,
    sdkVersion: options.sdk ?? `^${VERSION}`,
    cliVersion: options.cli ?? `^${VERSION}`,
  };
}

/** Writes a new plugin into `folder`, which must not exist or be empty. */
export function writePlugin(folder: string, spec: PluginSpec): string[] {
  if (existsSync(folder) && readdirSync(folder).length > 0) {
    throw new UsageError(`${folder} is not empty`);
  }
  const files = pluginFiles(spec);
  const manifest = files.get(MANIFEST_FILE);
  const check = checkManifest(String(manifest), folder);
  // The icon and a canvas widget's page are written below; everything else must be a valid
  // manifest already.
  const problems = check.problems.filter(
    (problem) => problem.path !== "icon" && !problem.path?.endsWith(".entry"),
  );
  if (problems.length > 0) {
    throw new UsageError(
      problems.map((problem) => `${problem.path}: ${problem.message}`).join("\n"),
    );
  }
  const written: string[] = [];
  for (const [path, content] of files) {
    const target = join(folder, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
    written.push(path);
  }
  return written;
}

/**
 * The pnpm workspace that would take a plugin in `folder` as a member and that holds the SDK
 * itself (this repository), or null. There the plugin uses the workspace's packages.
 */
export function sdkWorkspace(folder: string): string | null {
  let root = dirname(folder);
  for (;;) {
    const file = join(root, "pnpm-workspace.yaml");
    if (existsSync(file)) {
      const sdk = join(root, "packages", "api", "package.json");
      if (!existsSync(sdk)) return null;
      if ((JSON.parse(readFileSync(sdk, "utf8")) as { name?: string }).name !== SDK_PACKAGE) {
        return null;
      }
      const parent = relative(root, dirname(folder)).split("\\").join("/");
      const member = readFileSync(file, "utf8")
        .split("\n")
        .some((line) => line.trim().replace(/^-\s*/, "").replace(/["']/g, "") === `${parent}/*`);
      return member ? root : null;
    }
    const up = dirname(root);
    if (up === root) return null;
    root = up;
  }
}

/** The `create` command. */
export async function createCommand(options: CreateOptions): Promise<number> {
  const interactive = !options.yes && Boolean(process.stdin.isTTY && process.stdout.isTTY);
  const asker = interactive ? terminalAsker() : null;
  let spec: PluginSpec;
  try {
    spec = await resolveSpec(options, asker);
  } finally {
    asker?.close();
  }
  const folder = resolve(options.folder ?? slugify(spec.name));
  const workspace = options.sdk || options.cli ? null : sdkWorkspace(folder);
  if (workspace) spec = { ...spec, sdkVersion: "workspace:*", cliVersion: "workspace:*" };
  const written = writePlugin(folder, spec);
  const shown = relative(process.cwd(), folder) || ".";
  say(`${green("✓")} created ${bold(spec.name)} (${spec.id}) in ${shown}`);
  for (const path of written) say(dim(`  ${path}`));
  say();
  say("Next:");
  say(`  cd ${shown}`);
  say(workspace ? "  pnpm install" : "  npm install");
  const widget = isWidgetTemplate(spec.template);
  const isTool = spec.template === "ai-tool";
  const next = widget
    ? `# then add “${spec.commandTitle}” with Customize Widgets in ${PRODUCT}`
    : isTool
      ? `# then ask AI Chat in ${PRODUCT} to use “${spec.commandTitle}”`
      : `# then run “${spec.commandTitle}” in ${PRODUCT}`;
  say(`  ${workspace ? "pnpm" : "npm run"} dev     ${dim(next)}`);
  const prefix =
    spec.template === "canvas-widget"
      ? `assets/${commandName(spec)}/index`
      : `src/${widget ? "widgets/" : isTool ? "tools/" : ""}${commandName(spec)}.`;
  const source =
    written.find((path) => path.startsWith(prefix) && !path.includes(".test.")) ?? prefix;
  say(
    dim(
      isTool
        ? `Its tool lives in ${source}; the model gets the new version with the next call.`
        : `Its ${widget ? "widget" : "command"} lives in ${source}; edit it and ${
            widget ? "the widget" : "the bar"
          } updates.`,
    ),
  );
  return 0;
}
