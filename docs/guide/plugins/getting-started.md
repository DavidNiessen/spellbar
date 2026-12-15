# Getting started with plugins

A Spellbar plugin is a folder with a manifest, `spellbar.json`, and one JavaScript module per
command in `dist/`. Commands are written in TypeScript with React and `@spellbar/api`; the bar
shows what they render with its own components, so a plugin looks and behaves like a
built-in command. The contract is in [the extensions spec](../../spec/extensions.md).

`@spellbar/cli` (the `spellbar-plugin` command) creates, runs, checks, tests and packs plugins.
Until `@spellbar/api` and `@spellbar/cli` are on npm, create plugins inside this repository under
`examples/plugins/`: `create` notices the workspace and links both packages from it.

Spellbar was called Glinto before. A plugin folder made then has a `glinto.json`: rename it to
`spellbar.json`, and `@glinto/api` and `@glinto/cli` in `package.json` and imports to
`@spellbar/api` and `@spellbar/cli`.

## 0. Create a plugin

```sh
node packages/cli/bin/spellbar-plugin.js create examples/plugins/todo  # or: npx @spellbar/cli create
cd examples/plugins/todo
pnpm install                                                           # npm install outside this repository
```

`create` asks for a name, author, description, template and the first command's title; pass
`--yes` with `--name`, `--author`, `--description`, `--template` and `--title` to ask nothing.
The templates are `list`, `detail`, `form`, `no-view`, `background`, `tray`, `widget`,
`canvas-widget` and `ai-tool`. Each writes `spellbar.json`, `package.json`, `tsconfig.json`,
`biome.json`, a README, a CHANGELOG, a 512 px icon, the command in `src/` and a test next to it;
the widget templates write a widget instead (see [Widgets](widgets.md)) and `ai-tool` a tool
the model may call (see [AI tools](ai-tools.md)).

The rest of this page writes a to-do plugin by hand to show what the files contain.

## 1. The manifest

```json
{
  "id": "acme.todo",
  "name": "Todo",
  "version": "1.0.0",
  "description": "A to-do list in the bar.",
  "author": "acme",
  "engine": "^1.0.0",
  "preferences": [
    { "name": "owner", "type": "text", "title": "Your Name", "required": true }
  ],
  "commands": [
    { "name": "todos", "title": "Show To-dos", "mode": "view" },
    { "name": "count", "title": "Count To-dos", "mode": "background", "interval": "15m" }
  ]
}
```

Capabilities (`"capabilities": { "clipboard": ["write"] }`) say what the plugin may do beyond
its own storage. The first time a command uses one, the bar asks the user: Don't Allow, Always
Allow or Allow Once. This plugin needs none: actions such as `Action.Copy` are the user's own
doing, only calls like `clipboard.copy()` need `clipboard`. `lint` reports capabilities that
are used but not declared, and declared but never used. Required
preferences without a default are asked for in a form before the first run.

## 2. A view command

`src/todos.tsx`:

```tsx
import { Action, ActionPanel, List, useLocalStorage } from "@spellbar/api";

export default function Todos() {
  // LocalStorage keeps strings, numbers and booleans; lists go in as JSON.
  const { value = "[]", setValue } = useLocalStorage<string>("todos", "[]");
  const todos = JSON.parse(value) as string[];
  return (
    <List searchBarPlaceholder="Filter to-dos">
      {todos.map((todo) => (
        <List.Item
          key={todo}
          id={todo}
          title={todo}
          actions={
            <ActionPanel>
              <Action.Copy content={todo} />
              <Action
                title="Done"
                style="destructive"
                onAction={() => setValue(JSON.stringify(todos.filter((other) => other !== todo)))}
              />
            </ActionPanel>
          }
        />
      ))}
    </List>
  );
}
```

The list re-renders whenever the state changes, also after the command returned: loading data
with `usePromise` or `useFetch` shows a loading list first and the rows when they arrive.

## 3. A background command

`src/count.ts`:

```ts
import { LocalStorage, updateCommandMetadata } from "@spellbar/api";

export default async function count() {
  const todos = JSON.parse((await LocalStorage.getItem<string>("todos")) ?? "[]") as string[];
  await updateCommandMetadata({ subtitle: `${todos.length} open` });
}
```

It runs every 15 minutes (at least every minute is allowed) without UI, and its subtitle
shows in root search.

## 4. Develop against the running app

With Spellbar running:

```sh
pnpm dev        # spellbar-plugin dev
```

`dev` bundles every command into `dist/` on each save, loads the folder into the running app
over its control socket (nothing is written to `settings.toml`) and reloads only this plugin
after each build. An open view of the plugin renders again in place; a view that cannot (one
pushed by an action, or a plugin that no longer loads) closes and the bar goes back with a
toast. `console.log` output and errors appear in the terminal, with stack traces mapped back
to `src/`. Stopping `dev` unloads the plugin again. If Spellbar is not running yet, `dev` waits
for it.

Type “show to-dos” in the bar. Settings › Extensions lists the plugin with its permissions,
its preferences and each command's own preferences.

## 5. Test

`@spellbar/api/testing` renders a command without the app: a fake host records toasts, HUDs,
clipboard writes, storage, opened URLs and requests. Options set preferences, storage, the
clipboard and a `fetch` handler.

`src/todos.test.tsx`:

```tsx
import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import Todos from "./todos";

afterEach(cleanup);

test("marks a to-do done", async () => {
  const { view, host } = await render(Todos, {
    storage: { todos: JSON.stringify(["Milk", "Bread"]) },
  });
  await view.action("Copy to Clipboard", { item: "Milk" });
  expect(host.clipboard).toBe("Milk");
  await view.action("Done", { item: "Milk" });
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["Bread"]);
});
```

`pnpm test` (`spellbar-plugin test`) runs `src/**/*.test.ts[x]` with Vitest; `run(command)`
does the same for commands without a view.

## 6. Check, build and pack

```sh
pnpm lint       # manifest, Biome, icon (512 x 512 PNG or SVG), README, undeclared hosts and
                # capabilities, Node built-ins and eval
pnpm build      # validates spellbar.json and writes dist/<command>.js
pnpm pack       # build, then <id>-<version>.spellbar with its SHA-256
```

Problems print as `path: reason`, for example `commands[1].interval: background commands run
at most once a minute`, and make the command fail. `@spellbar/api`, `react` and
`react/jsx-runtime` stay imports in `dist/`: Spellbar provides them.

To load a built plugin without `dev`, add its folder (or the folder above it) to
`settings.toml` and run **Reload Plugins** after each build:

```toml
[plugins]
dev-folders = ["~/code/todo"]
```

[`examples/plugins/issues`](../../../examples/plugins/issues) uses forms, navigation,
`fetch`, a background command and a tray menu, and
[`examples/plugins/connections`](../../../examples/plugins/connections) asks the model, keeps
a WebSocket open and signs in with OAuth; `pnpm --filter "./examples/plugins/*" build` builds
every example.

## 7. Share it

Others install a plugin from its git repository, so commit `dist/` along with the source
(Spellbar installs what you built and never runs a build itself), and tag releases:

```text
Settings › Store › Manage › Install from Source:  you/todo#v1.0.0
```

A `.spellbar` file from `pnpm pack` installs the same way, by path or `https://` URL. To list
several plugins, publish a marketplace: see [Running a marketplace](marketplaces.md).
