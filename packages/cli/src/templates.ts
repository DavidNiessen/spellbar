/**
 * What `create` writes: a manifest, the npm and TypeScript set-up, Biome's configuration, a
 * README, an icon, and one command, widget or AI tool with a test, from one of nine templates.
 */

import { CLI_COMMAND, CLI_PACKAGE, MANIFEST_FILE, SCHEMA_URL, SDK_PACKAGE } from "./brand";
import type { CommandMode, Manifest } from "./manifest";
import { placeholderIcon } from "./png";

export const TEMPLATES = [
  "list",
  "detail",
  "form",
  "no-view",
  "background",
  "tray",
  "widget",
  "canvas-widget",
  "ai-tool",
] as const;
export type Template = (typeof TEMPLATES)[number];

export const TEMPLATE_DESCRIPTIONS: Record<Template, string> = {
  list: "a searchable list with actions",
  detail: "a Markdown page with metadata",
  form: "a form that checks and saves its input",
  "no-view": "a command that does its work and confirms in the HUD",
  background: "a command that runs on an interval and updates its subtitle",
  tray: "a menu in the menu bar or tray",
  widget: "a widget for the bar's widget row, the desktop and the dock",
  "canvas-widget": "a widget drawn with your own HTML, CSS and JavaScript",
  "ai-tool": "a tool Spellbar's AI model may call in chat",
};

/** Templates that make a widget instead of a command. */
export function isWidgetTemplate(template: Template): boolean {
  return template === "widget" || template === "canvas-widget";
}

/** Templates that make something other than a command. */
type NotCommand = "widget" | "canvas-widget" | "ai-tool";

const MODES: Record<Exclude<Template, NotCommand>, CommandMode> = {
  list: "view",
  detail: "view",
  form: "view",
  "no-view": "no-view",
  background: "background",
  tray: "tray",
};

/** What a new plugin is made from. */
export interface PluginSpec {
  id: string;
  name: string;
  description: string;
  author: string;
  template: Template;
  /** The title of its first command. */
  commandTitle: string;
  /** The npm version specs of the SDK and this tool. */
  sdkVersion: string;
  cliVersion: string;
}

/** Lowercase words joined by hyphens: `Search To-dos!` → `search-to-dos`. */
export function slugify(text: string): string {
  return (
    text
      .normalize("NFKD")
      .replace(/[̀-ͯ]/g, "")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "") || "plugin"
  );
}

/** A plugin ID from an author and a name: `acme.todo-list`. */
export function pluginId(author: string, name: string): string {
  const owner = slugify(author).replaceAll("-", "") || "me";
  return `${/^[a-z]/.test(owner) ? owner : `x${owner}`}.${slugify(name)}`;
}

/** The command's name, from its title. */
export function commandName(spec: PluginSpec): string {
  return slugify(spec.commandTitle);
}

/**
 * JSON as Biome and Prettier format it: objects one key per line, arrays of plain values on
 * one line when it fits in 100 columns.
 */
export function formatJson(value: unknown, indent = "", key = ""): string {
  const inner = `${indent}  `;
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    const flat = value.every((item) => item === null || typeof item !== "object");
    const inline = `[${value.map((item) => JSON.stringify(item)).join(", ")}]`;
    if (flat && indent.length + key.length + inline.length <= 100) return inline;
    return `[\n${value.map((item) => `${inner}${formatJson(item, inner)}`).join(",\n")}\n${indent}]`;
  }
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value).filter(([, item]) => item !== undefined);
    if (entries.length === 0) return "{}";
    return `{\n${entries
      .map(([name, item]) => {
        const prefix = `${inner}${JSON.stringify(name)}: `;
        return `${prefix}${formatJson(item, inner, prefix.slice(inner.length))}`;
      })
      .join(",\n")}\n${indent}}`;
  }
  return JSON.stringify(value);
}

const json = (value: unknown): string => `${formatJson(value)}\n`;

function manifest(spec: PluginSpec): string {
  const value: Manifest & { $schema: string } = {
    $schema: SCHEMA_URL,
    id: spec.id,
    name: spec.name,
    version: "1.0.0",
    description: spec.description,
    author: spec.author,
    license: "MIT",
    icon: "assets/icon.png",
    categories: ["other"],
    engine: "^1.0.0",
  };
  const description = TEMPLATE_DESCRIPTIONS[spec.template].replace(/^./, (c) => c.toUpperCase());
  if (spec.template === "widget") {
    value.widgets = [
      {
        name: commandName(spec),
        title: spec.commandTitle,
        description,
        sizes: ["small", "medium"],
        interval: "15m",
      },
    ];
    return json(value);
  }
  if (spec.template === "canvas-widget") {
    value.widgets = [
      {
        name: commandName(spec),
        title: spec.commandTitle,
        description,
        kind: "canvas",
        entry: `assets/${commandName(spec)}/index.html`,
        sizes: ["medium", "large"],
      },
    ];
    return json(value);
  }
  if (spec.template === "ai-tool") {
    value.capabilities = { "ai.tools": true };
    value.tools = [
      {
        name: commandName(spec),
        title: spec.commandTitle,
        description:
          "Counts the words, sentences and characters of a text. Use it when the user asks how long a text is.",
        input: {
          type: "object",
          properties: { text: { type: "string", description: "The text to count" } },
          required: ["text"],
        },
        approval: "allow",
      },
    ];
    return json(value);
  }
  const mode = MODES[spec.template];
  const command: Record<string, unknown> = {
    name: commandName(spec),
    title: spec.commandTitle,
    description,
    mode,
  };
  if (spec.template === "no-view") {
    command.arguments = [{ name: "name", type: "text", placeholder: "Name" }];
  }
  if (spec.template === "background") command.interval = "15m";
  value.commands = [command as unknown as NonNullable<Manifest["commands"]>[number]];
  return json(value);
}

function packageJson(spec: PluginSpec): string {
  return json({
    name: slugify(spec.name),
    version: "1.0.0",
    private: true,
    description: spec.description,
    license: "MIT",
    type: "module",
    scripts: {
      dev: `${CLI_COMMAND} dev`,
      build: `${CLI_COMMAND} build`,
      lint: `${CLI_COMMAND} lint`,
      test: `${CLI_COMMAND} test`,
      typecheck: "tsc",
      pack: `${CLI_COMMAND} pack`,
    },
    devDependencies: {
      [SDK_PACKAGE]: spec.sdkVersion,
      [CLI_PACKAGE]: spec.cliVersion,
      "@types/react": "^19.3.3",
      react: "^19.3.1",
      typescript: "^7.0.2",
      vitest: "^5.1.2",
    },
  });
}

const TSCONFIG = json({
  compilerOptions: {
    target: "ES2023",
    lib: ["ES2023"],
    module: "ESNext",
    moduleResolution: "Bundler",
    jsx: "react-jsx",
    strict: true,
    isolatedModules: true,
    verbatimModuleSyntax: true,
    skipLibCheck: true,
    noEmit: true,
    types: [],
  },
  // The plugin runtime's globals (console, timers) as the SDK declares them.
  include: ["src", `node_modules/${SDK_PACKAGE}/src/globals.d.ts`],
});

const BIOME = json({
  $schema: "https://biomejs.dev/schemas/2.6.10/schema.json",
  files: { includes: ["**", "!dist", "!node_modules"] },
  formatter: { indentStyle: "space", indentWidth: 2, lineWidth: 100 },
  linter: {
    rules: {
      preset: "recommended",
      suspicious: { noConsole: "off" },
    },
  },
  assist: { actions: { source: { organizeImports: "on" } } },
});

const GITIGNORE = `node_modules/
*.spellbar
# Source maps of development builds; dist/ itself is committed for the marketplace.
dist/*.map
`;

function readme(spec: PluginSpec): string {
  return `# ${spec.name}

${spec.description}

## ${isWidgetTemplate(spec.template) ? "Widgets" : spec.template === "ai-tool" ? "AI Tools" : "Commands"}

- **${spec.commandTitle}**: ${TEMPLATE_DESCRIPTIONS[spec.template]}.

## Permissions

${
  spec.template === "ai-tool"
    ? "This plugin offers tools to Spellbar's AI model (`ai.tools`); it asks for nothing else."
    : "This plugin asks for no capabilities."
}

## Development

\`\`\`sh
npm install
npm run dev     # builds on save and reloads the plugin in the running app
npm test        # runs the tests in src/*.test.tsx
npm run lint    # checks the manifest, the code and the assets
npm run build   # the production build in dist/
npm run pack    # ${spec.id}-<version>.spellbar, for release assets and direct installs
\`\`\`
`;
}

const CHANGELOG = `# Changelog

## 1.0.0

- First release.
`;

// --- Commands -------------------------------------------------------------------------

function listCommand(spec: PluginSpec): [string, string] {
  return [
    `import { Action, ActionPanel, List, showToast } from "${SDK_PACKAGE}";

interface Fruit {
  id: string;
  name: string;
  color: string;
  season: string;
  emoji: string;
}

const fruits: Fruit[] = [
  { id: "apple", name: "Apple", color: "Red", season: "Autumn", emoji: "🍎" },
  { id: "banana", name: "Banana", color: "Yellow", season: "All year", emoji: "🍌" },
  { id: "cherry", name: "Cherry", color: "Red", season: "Summer", emoji: "🍒" },
  { id: "kiwi", name: "Kiwi", color: "Green", season: "Winter", emoji: "🥝" },
];

export default function Command() {
  return (
    <List searchBarPlaceholder="Search fruit">
      <List.Section title="Fruit">
        {fruits.map((fruit) => (
          <List.Item
            key={fruit.id}
            id={fruit.id}
            icon={fruit.emoji}
            title={fruit.name}
            subtitle={fruit.season}
            keywords={[fruit.color, fruit.season]}
            accessories={[{ tag: fruit.color }]}
            actions={
              <ActionPanel>
                <Action.Copy title="Copy Name" content={fruit.name} />
                <Action
                  title="Pick Fruit"
                  onAction={() => showToast({ style: "success", title: \`Picked \${fruit.name}\` })}
                />
              </ActionPanel>
            }
          />
        ))}
      </List.Section>
    </List>
  );
}
`,
    `import { cleanup, render } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import Command from "./${commandName(spec)}";

afterEach(cleanup);

test("lists the fruit", async () => {
  const { view } = await render(Command);
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual([
    "Apple",
    "Banana",
    "Cherry",
    "Kiwi",
  ]);
});

test("picks a fruit", async () => {
  const { view, host } = await render(Command);
  await view.action("Pick Fruit", { item: "kiwi" });
  expect(host.toasts.at(-1)).toMatchObject({ style: "success", title: "Picked Kiwi" });
  await view.action("Copy Name", { item: "banana" });
  expect(host.clipboard).toBe("Banana");
});
`,
  ];
}

function detailCommand(spec: PluginSpec): [string, string] {
  return [
    `import { Action, ActionPanel, Detail, environment } from "${SDK_PACKAGE}";

const PLATFORMS: Record<string, string> = { macos: "macOS", windows: "Windows", linux: "Linux" };

export default function Command() {
  const markdown = \`# ${spec.name}

Plugins render **Markdown** with \\\`code\\\`, tables and [links](${SCHEMA_URL.replace(/schemas\/.*$/, "docs/plugins/components/")}):

| Key | Value |
| --- | --- |
| Plugin | \${environment.pluginName} |
| Version | \${environment.pluginVersion} |
\`;
  return (
    <Detail
      markdown={markdown}
      metadata={
        <Detail.Metadata>
          <Detail.Metadata.Label
            title="Platform"
            text={PLATFORMS[environment.platform] ?? environment.platform}
          />
          <Detail.Metadata.Label title="API" text={environment.apiVersion} />
        </Detail.Metadata>
      }
      actions={
        <ActionPanel>
          <Action.Copy title="Copy Markdown" content={markdown} />
        </ActionPanel>
      }
    />
  );
}
`,
    `import { cleanup, render } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import Command from "./${commandName(spec)}";

afterEach(cleanup);

test("shows the plugin's details", async () => {
  const { view } = await render(Command, {
    environment: { pluginName: "${spec.name}", pluginVersion: "1.0.0" },
  });
  expect(view.tree.type).toBe("detail");
  expect(String(view.tree.props.markdown)).toContain("| Version | 1.0.0 |");
  expect(view.findAll("metadata-label").map((label) => label.props.title)).toEqual([
    "Platform",
    "API",
  ]);
});
`,
  ];
}

function formCommand(spec: PluginSpec): [string, string] {
  return [
    `import { Action, ActionPanel, Form, LocalStorage, showToast } from "${SDK_PACKAGE}";

export default function Command() {
  return (
    <Form
      description="Notes are kept in the plugin's own storage."
      actions={
        <ActionPanel>
          <Action.SubmitForm
            title="Save Note"
            onSubmit={async (values) => {
              const title = String(values.title ?? "").trim();
              if (title.length < 3) {
                return { errors: { title: "Use at least three characters" } };
              }
              await LocalStorage.setItem(\`note:\${title}\`, String(values.body ?? ""));
              await showToast({ style: "success", title: \`Saved “\${title}”\` });
              return undefined;
            }}
          />
        </ActionPanel>
      }
    >
      <Form.TextField id="title" title="Title" placeholder="Shopping" required />
      <Form.TextArea id="body" title="Note" placeholder="Milk, eggs, bread" />
      <Form.Checkbox id="pinned" label="Pin to the top" defaultValue={false} />
    </Form>
  );
}
`,
    `import { cleanup, render } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import Command from "./${commandName(spec)}";

afterEach(cleanup);

test("refuses a short title", async () => {
  const { view, host } = await render(Command);
  await view.submit({ title: "ab", body: "", pinned: false });
  expect(view.rejection).toEqual({ errors: { title: "Use at least three characters" } });
  expect(host.storage.size).toBe(0);
});

test("saves a note", async () => {
  const { view, host } = await render(Command);
  await view.submit({ title: "Shopping", body: "Milk", pinned: true });
  expect(host.storage.get("note:Shopping")).toBe("Milk");
  expect(host.toasts.at(-1)?.title).toBe("Saved “Shopping”");
});
`,
  ];
}

function noViewCommand(spec: PluginSpec): [string, string] {
  return [
    `import { showHud } from "${SDK_PACKAGE}";

export default async function Command({ arguments: args }: { arguments: { name?: string } }) {
  const name = args.name?.trim() || "world";
  await showHud(\`Hello, \${name}!\`);
}
`,
    `import { cleanup, run } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import Command from "./${commandName(spec)}";

afterEach(cleanup);

test("greets by name", async () => {
  const host = await run(Command, { arguments: { name: "Ada" } });
  expect(host.huds).toEqual(["Hello, Ada!"]);
});

test("greets the world without a name", async () => {
  const host = await run(Command);
  expect(host.huds).toEqual(["Hello, world!"]);
});
`,
  ];
}

function backgroundCommand(spec: PluginSpec): [string, string] {
  return [
    `import { LocalStorage, updateCommandMetadata } from "${SDK_PACKAGE}";

// Runs every 15 minutes (see the manifest's interval) without UI; its subtitle shows in
// root search.
export default async function Command() {
  const runs = Number((await LocalStorage.getItem<number>("runs")) ?? 0) + 1;
  await LocalStorage.setItem("runs", runs);
  await updateCommandMetadata({ subtitle: \`Ran \${runs} \${runs === 1 ? "time" : "times"}\` });
}
`,
    `import { cleanup, MockHost, run } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import Command from "./${commandName(spec)}";

afterEach(cleanup);

test("counts its runs in the subtitle", async () => {
  const host = new MockHost();
  await run(Command, { host });
  expect(host.subtitle).toBe("Ran 1 time");
  await run(Command, { host });
  expect(host.subtitle).toBe("Ran 2 times");
});
`,
  ];
}

function trayCommand(spec: PluginSpec): [string, string] {
  return [
    `import { showHud, Tray } from "${SDK_PACKAGE}";
import { useState } from "react";

export default function Command() {
  const [count, setCount] = useState(0);
  return (
    <Tray title={String(count)} tooltip="${spec.name}">
      <Tray.Item title="Add One" onAction={() => setCount(count + 1)} />
      <Tray.Item title="Reset" disabled={count === 0} onAction={() => setCount(0)} />
      <Tray.Separator />
      <Tray.Item title="Say Hello" onAction={() => showHud("Hello from the tray")} />
    </Tray>
  );
}
`,
    `import { cleanup, render } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import Command from "./${commandName(spec)}";

afterEach(cleanup);

test("counts in its title", async () => {
  const { view } = await render(Command);
  expect(view.tree.props.title).toBe("0");
  await view.action("Add One");
  await view.action("Add One");
  expect(view.tree.props.title).toBe("2");
  expect(view.find("tray-item", { title: "Reset" })?.props.disabled).toBe(false);
});

test("greets in the HUD", async () => {
  const { view, host } = await render(Command);
  await view.action("Say Hello");
  expect(host.huds).toEqual(["Hello from the tray"]);
});
`,
  ];
}

// --- Widgets --------------------------------------------------------------------------

function templateWidget(spec: PluginSpec): [string, string] {
  return [
    `import { Action, ActionPanel, LocalStorage, Widget, type WidgetProps } from "${SDK_PACKAGE}";
import { useEffect, useState } from "react";

const fruit = ["🍎", "🍌", "🍒", "🥝"];

export default function FruitWidget({ size }: WidgetProps) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    LocalStorage.getItem<number>("count").then((saved) => setCount(Number(saved ?? 0)));
  }, []);
  const add = async () => {
    await LocalStorage.setItem("count", count + 1);
    setCount(count + 1);
  };
  const actions = (
    <ActionPanel>
      <Action title="Add Fruit" onAction={add} />
    </ActionPanel>
  );
  if (size === "small") {
    return (
      <Widget title="${spec.commandTitle}" actions={actions}>
        <Widget.Stat value={count} label="pieces of fruit" icon={fruit[count % fruit.length]} />
      </Widget>
    );
  }
  return (
    <Widget title="${spec.commandTitle}" actions={actions}>
      <Widget.Tiles>
        {fruit.map((emoji, index) => (
          <Widget.Tile key={emoji} value={Math.floor((count + 3 - index) / 4)} label={emoji} />
        ))}
      </Widget.Tiles>
    </Widget>
  );
}
`,
    `import { cleanup, renderWidget } from "${SDK_PACKAGE}/testing";
import { afterEach, expect, test } from "vitest";
import FruitWidget from "./${commandName(spec)}";

afterEach(cleanup);

test("counts fruit when small", async () => {
  const { view } = await renderWidget(FruitWidget, { size: "small" });
  expect(view.find("widget-stat")?.props.value).toBe("0");
  await view.action("Add Fruit");
  expect(view.find("widget-stat")?.props.value).toBe("1");
});

test("shows a tile per fruit when medium", async () => {
  const { view } = await renderWidget(FruitWidget, { size: "medium" });
  expect(view.findAll("widget-tile")).toHaveLength(4);
});
`,
  ];
}

function canvasPage(spec: PluginSpec): string {
  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>${spec.commandTitle}</title>
    <link rel="stylesheet" href="widget.css" />
  </head>
  <body>
    <canvas id="stage"></canvas>
    <p id="bounces">0 bounces</p>
    <script src="widget.js"></script>
  </body>
</html>
`;
}

const CANVAS_CSS = `html,
body {
  height: 100%;
  margin: 0;
  overflow: hidden;
  background: transparent;
  color: #888;
  font: 12px system-ui, sans-serif;
}

canvas {
  width: 100%;
  height: 100%;
}

#bounces {
  position: absolute;
  right: 8px;
  bottom: 4px;
  margin: 0;
}
`;

const CANVAS_SCRIPT = `// A canvas widget runs in a sandboxed frame. \`window.spellbar\` is its bridge to the app:
// storage, preferences, environment, fetch (with the network capability) and open.
const canvas = document.getElementById("stage");
const label = document.getElementById("bounces");
const context = canvas.getContext("2d");
const ball = { x: 30, y: 30, dx: 2.2, dy: 1.6, r: 10 };
let bounces = 0;

window.spellbar.storage.get("bounces").then((saved) => {
  bounces = Number(saved ?? 0);
  label.textContent = \`\${bounces} bounces\`;
});

function bounce() {
  bounces += 1;
  label.textContent = \`\${bounces} bounces\`;
  // Saved now and then: storage calls go through the app.
  if (bounces % 10 === 0) window.spellbar.storage.set("bounces", bounces);
}

function frame() {
  const { width, height } = canvas.getBoundingClientRect();
  canvas.width = width * devicePixelRatio;
  canvas.height = height * devicePixelRatio;
  context.scale(devicePixelRatio, devicePixelRatio);
  ball.x += ball.dx;
  ball.y += ball.dy;
  if (ball.x < ball.r || ball.x > width - ball.r) {
    ball.dx = -ball.dx;
    bounce();
  }
  if (ball.y < ball.r || ball.y > height - ball.r) {
    ball.dy = -ball.dy;
    bounce();
  }
  context.fillStyle = "#7c5cff";
  context.beginPath();
  context.arc(ball.x, ball.y, ball.r, 0, Math.PI * 2);
  context.fill();
  // Animation frames pause while the widget is hidden and run at most 30 times a second.
  requestAnimationFrame(frame);
}

requestAnimationFrame(frame);
`;

const RAW_TYPES = `// Files imported as text, for the tests.
declare module "*?raw" {
  const text: string;
  export default text;
}
`;

function canvasTest(spec: PluginSpec): string {
  const name = commandName(spec);
  return `import { expect, test } from "vitest";
import page from "../assets/${name}/index.html?raw";
import script from "../assets/${name}/widget.js?raw";

// The frame's policy blocks inline scripts, other sites and network requests.
test("the page loads everything from its own files", () => {
  expect(page).not.toMatch(/<script>(?!<\\/script>)/);
  expect(page).not.toMatch(/(src|href)="(https?:)?\\/\\//);
  expect(page).toContain('<script src="widget.js">');
});

test("the script talks to the app only through the bridge", () => {
  expect(script).not.toMatch(/\\bfetch\\(|XMLHttpRequest|WebSocket/);
  expect(script).toContain("window.spellbar.storage");
});
`;
}

const COMMANDS: Record<Exclude<Template, NotCommand>, (spec: PluginSpec) => [string, string]> = {
  list: listCommand,
  detail: detailCommand,
  form: formCommand,
  "no-view": noViewCommand,
  background: backgroundCommand,
  tray: trayCommand,
};

// --- AI tools -------------------------------------------------------------------------

function aiTool(spec: PluginSpec): [string, string] {
  const name = commandName(spec);
  return [
    `import { defineTool } from "${SDK_PACKAGE}";

/**
 * The model calls this tool with input checked against the schema in spellbar.json. What
 * \`run\` returns goes back to the model; throw an Error to tell it what went wrong.
 */
export default defineTool<{ text: string }>({
  run({ text }) {
    const trimmed = text.trim();
    if (!trimmed) throw new Error("The text is empty.");
    return {
      words: trimmed.split(/\\s+/).length,
      sentences: trimmed.split(/[.!?]+(?:\\s|$)/).filter(Boolean).length,
      characters: [...text].length,
    };
  },
});
`,
    `import { expect, test } from "vitest";
import countText from "./${name}";

test("counts words, sentences and characters", async () => {
  await expect(countText({ text: "One two. Three!" })).resolves.toEqual({
    words: 3,
    sentences: 2,
    characters: 15,
  });
});

test("refuses an empty text", async () => {
  await expect(countText({ text: "  " })).rejects.toThrow("empty");
});
`,
  ];
}

/** Colours of the placeholder icon, picked by the plugin ID. */
const PALETTE: [string, string][] = [
  ["#5b6cff", "#b44dff"],
  ["#ff7a45", "#ff3d77"],
  ["#13b6a8", "#2f80ed"],
  ["#f2994a", "#eb5757"],
  ["#27ae60", "#56ccf2"],
  ["#9b51e0", "#2d9cdb"],
];

/** The files of a new plugin, by path relative to its folder. */
export function pluginFiles(spec: PluginSpec): Map<string, string | Buffer> {
  const name = commandName(spec);
  let hash = 0;
  for (const char of spec.id) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  const [from, to] = PALETTE[hash % PALETTE.length] ?? PALETTE[0] ?? ["#5b6cff", "#b44dff"];
  const common: [string, string | Buffer][] = [
    [MANIFEST_FILE, manifest(spec)],
    ["package.json", packageJson(spec)],
    ["tsconfig.json", TSCONFIG],
    ["biome.json", BIOME],
    [".gitignore", GITIGNORE],
    ["README.md", readme(spec)],
    ["CHANGELOG.md", CHANGELOG],
    ["assets/icon.png", placeholderIcon(from, to)],
  ];
  if (spec.template === "widget") {
    const [source, test] = templateWidget(spec);
    return new Map([
      ...common,
      [`src/widgets/${name}.tsx`, source],
      [`src/widgets/${name}.test.tsx`, test],
    ]);
  }
  if (spec.template === "canvas-widget") {
    return new Map([
      ...common,
      [`assets/${name}/index.html`, canvasPage(spec)],
      [`assets/${name}/widget.css`, CANVAS_CSS],
      [`assets/${name}/widget.js`, CANVAS_SCRIPT],
      ["src/raw.d.ts", RAW_TYPES],
      [`src/${name}.test.ts`, canvasTest(spec)],
    ]);
  }
  if (spec.template === "ai-tool") {
    const [source, test] = aiTool(spec);
    return new Map([
      ...common,
      [`src/tools/${name}.ts`, source],
      [`src/tools/${name}.test.ts`, test],
    ]);
  }
  const extension = spec.template === "no-view" || spec.template === "background" ? "ts" : "tsx";
  const [source, test] = COMMANDS[spec.template](spec);
  return new Map<string, string | Buffer>([
    ...common,
    [`src/${name}.${extension}`, source],
    [`src/${name}.test.${extension}`, test],
  ]);
}
