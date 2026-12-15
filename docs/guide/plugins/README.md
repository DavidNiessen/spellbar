# Building plugins

Plugins add commands, views, widgets and background work to Spellbar. They are written in
TypeScript with React and `@spellbar/api`, and the bar draws what they render with its own
components, so a plugin looks, sounds to a screen reader and answers the keyboard exactly like
a built-in command.

```tsx
import { Action, ActionPanel, List } from "@spellbar/api";

export default function Greetings() {
  return (
    <List searchBarPlaceholder="Filter greetings">
      {["Hello", "Hallo", "Bonjour"].map((word) => (
        <List.Item
          key={word}
          id={word}
          title={word}
          actions={
            <ActionPanel>
              <Action.Copy content={word} />
            </ActionPanel>
          }
        />
      ))}
    </List>
  );
}
```

## How plugins work

- A plugin is a folder with a manifest, `spellbar.json`, and one built module per command in
  `dist/`. The manifest names its commands, widgets, preferences and the
  [capabilities](capabilities.md) it needs.
- Plugins run in Spellbar's plugin host, a separate process with one small JavaScript runtime
  per plugin. There is no Node.js and no browser: the SDK provides `fetch`, storage, the
  clipboard and the rest, each checked against the plugin's capabilities.
- Users install plugins from a [marketplace](marketplaces.md) or straight from a git
  repository. The official marketplace is [this repository](../../../extensions/CONTRIBUTING.md).

## Where to go next

| Page | What it covers |
| --- | --- |
| [Getting started](getting-started.md) | create, run, test and pack a first plugin |
| [The manifest](manifest.md) | `spellbar.json`: commands, modes, arguments, preferences |
| [The CLI](cli.md) | `spellbar-plugin`: create, dev, build, lint, test, pack, marketplace |
| [Components](components.md) | List, Grid, Detail, Form, ActionPanel, Action, Tray |
| [Hooks](hooks.md) | loading data, fetching, storage, preferences, navigation |
| [Host APIs](apis.md) | toasts, HUDs, the clipboard, storage, environment, opening things |
| [Capabilities](capabilities.md) | what a plugin may do and how users decide |
| [Widgets](widgets.md) | template and canvas widgets for the bar, the desktop and the dock |
| [AI tools](ai-tools.md) | offering functions to Spellbar's AI model in chat |
| [Themes](themes.md) | `theme.json`, contrast rules and the editor |
| [Running a marketplace](marketplaces.md) | publishing plugins and themes from a git repository |
| [The official marketplace](../../../extensions/CONTRIBUTING.md) | submitting to the marketplace built into the app |
| [API reference](https://davidniessen.github.io/spellbar/docs/api/) | every export of `@spellbar/api` |
