# The manifest

Every plugin has a `spellbar.json` at its root. It tells Spellbar what the plugin offers and
what it needs, before any of its code runs. The JSON Schema is
[`plugin-manifest.v1.json`](https://davidniessen.github.io/spellbar/schemas/plugin-manifest.v1.json):
point `$schema` at it and your editor completes and checks the file.

```json
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/plugin-manifest.v1.json",
  "id": "acme.issues",
  "name": "Issues",
  "version": "1.2.0",
  "description": "Search and create issues.",
  "author": "acme",
  "license": "MIT",
  "icon": "assets/icon.png",
  "categories": ["developer-tools", "productivity"],
  "platforms": ["macos", "windows", "linux"],
  "engine": "^1.0.0",
  "capabilities": {
    "network": ["api.example.com"],
    "clipboard": ["write"]
  },
  "preferences": [
    { "name": "token", "type": "password", "title": "API token", "required": true }
  ],
  "commands": [
    {
      "name": "search-issues",
      "title": "Search Issues",
      "mode": "view",
      "keywords": ["bug", "ticket"],
      "arguments": [{ "name": "query", "type": "text", "placeholder": "Filter" }]
    },
    { "name": "sync", "title": "Sync Issues", "mode": "background", "interval": "15m" },
    { "name": "open-count", "title": "Open Issues", "mode": "tray", "interval": "5m" }
  ],
  "widgets": [
    { "name": "status", "title": "Issue Status", "sizes": ["small", "medium"], "interval": "5m" }
  ]
}
```

## The plugin

| Key | Rules |
| --- | --- |
| `id` | lowercase reverse-DNS, such as `acme.issues`, at most 64 characters; unique in a marketplace |
| `name`, `description`, `author` | shown in root search, Settings and the store |
| `version` | semantic version |
| `license` | an SPDX expression |
| `icon` | a PNG or SVG in the plugin folder, 512 × 512 |
| `categories` | from `applications`, `communication`, `data`, `design-tools`, `developer-tools`, `documentation`, `finance`, `fun`, `media`, `news`, `productivity`, `security`, `system`, `web`, `other` |
| `platforms` | where it works; all three when left out |
| `engine` | the plugin API versions it supports, a semver range that must include the app's (now 1.0.0) |
| `capabilities` | what it may do beyond its own views and storage: see [Capabilities](capabilities.md) |

Unknown keys are errors, so a typo never goes unnoticed. Problems are reported with the path of
the value, such as `commands[1].mode: unknown variant "viw"`.

## Commands

Each command has a `name` (lowercase words joined by hyphens, which is also its module,
`dist/<name>.js`), a `title`, an optional `description`, `keywords`, `icon` and its `mode`:

| Mode | Behaviour |
| --- | --- |
| `view` | pushes a view (List, Grid, Detail or Form) onto the bar |
| `no-view` | runs, optionally shows a toast or HUD, and closes |
| `background` | runs every `interval` (at least `1m`) without UI; can set its subtitle in root search |
| `tray` | renders a menu in the menu bar, notification area or status notifier, refreshed every `interval` |

`view` and `no-view` commands take up to three `arguments`, typed in the search field:
`text`, `password` or `dropdown` (with `options`), each with a `name`, `placeholder` and
`required`. Intervals are a whole number with `s`, `m`, `h` or `d`.

## Preferences

Preferences are settings the user fills in: at the plugin level, or per command under a
command's `preferences`. Types: `text`, `password`, `checkbox`, `dropdown`, `number`, `file`,
`directory` and `app`. Each has a `name`, `title`, and optionally `description`,
`placeholder`, `required` and `default`.

Required preferences without a default are asked for in a form before the first run. Users
change them in Settings › Extensions. `password` values are kept in the system's credential
store. Read them with `getPreferenceValues()` or `usePreferences()`.

## Widgets

`widgets` lists the plugin's widgets with their `name`, `title`, `sizes` and refresh
`interval`; see [Widgets](widgets.md).

## AI tools

`tools` lists functions Spellbar's AI model may call in chat; see [AI tools](ai-tools.md).
