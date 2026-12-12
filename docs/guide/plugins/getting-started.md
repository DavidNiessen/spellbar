# Getting started with plugins

A Glinto plugin is a folder with a manifest, `glinto.json`, and one JavaScript module per
command in `dist/`. Commands are written in TypeScript with React and `@glinto/api`; the bar
shows what they render with its own components, so a plugin looks and behaves like a
built-in command. The contract is in [the extensions spec](../../spec/extensions.md).

Until `@glinto/cli` exists, a plugin is built with the script in this repository.

## 1. The manifest

```json
{
  "id": "acme.todo",
  "name": "Todo",
  "version": "1.0.0",
  "description": "A to-do list in the bar.",
  "author": "acme",
  "engine": "^1.0.0",
  "capabilities": { "clipboard": ["write"] },
  "preferences": [
    { "name": "owner", "type": "text", "title": "Your name", "required": true }
  ],
  "commands": [
    { "name": "todos", "title": "Show To-dos", "mode": "view" },
    { "name": "count", "title": "Count To-dos", "mode": "background", "interval": "15m" }
  ]
}
```

Capabilities say what the plugin may do beyond its own storage. The first time a command
uses one, the bar asks the user: Don't Allow, Always Allow or Allow Once. Required
preferences without a default are asked for in a form before the first run.

## 2. A view command

`src/todos.tsx`:

```tsx
import { Action, ActionPanel, List, useLocalStorage } from "@glinto/api";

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
import { LocalStorage, updateCommandMetadata } from "@glinto/api";

export default async function count() {
  const todos = JSON.parse((await LocalStorage.getItem<string>("todos")) ?? "[]") as string[];
  await updateCommandMetadata({ subtitle: `${todos.length} open` });
}
```

It runs every 15 minutes (at least every minute is allowed) without UI, and its subtitle
shows in root search.

## 4. Build and load

From the repository root:

```sh
node packages/api/scripts/build-plugin.mjs path/to/todo
```

This writes `dist/todos.js` and `dist/count.js`, leaving `@glinto/api`, `react` and
`react/jsx-runtime` as imports: Glinto provides them. Then add the folder (or the folder
above it) to `settings.toml`:

```toml
[plugins]
dev-folders = ["~/code/todo"]
```

Type “show to-dos” in the bar. After a change, build again and run **Reload Plugins**.
Settings › Extensions lists the plugin with its permissions, its preferences and each
command's own preferences.

For TypeScript checking, point `@glinto/api` at `packages/api/src/index.ts` as the examples'
`tsconfig.json` do. [`examples/plugins/issues`](../../../examples/plugins/issues) uses forms,
navigation, `fetch`, a background command and a tray menu.
