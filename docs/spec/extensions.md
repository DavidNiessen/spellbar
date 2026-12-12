# Plugins, widgets and the marketplace

Status: draft · Last updated: 2026-12-12

## 1. Goals

- Writing a plugin should feel like writing a small React app: TypeScript, hooks, hot reload.
- Plugins look and behave like built-in commands, on every OS, in every theme.
- A plugin can only do what its manifest declares and the user approved.
- A bad plugin can't freeze, crash or slow down the bar.
- Official plugins live in this repository and are submitted by pull request; anyone can also
  publish a marketplace of their own in any git repository, and users can add it.
- Installing never needs a server.

## 2. Anatomy of a plugin

```
my-plugin/
  spellbar.json        manifest
  package.json         npm metadata and dev dependencies only
  src/
    search-issues.tsx  a view command
    sync.ts            a background command
    widgets/
      status.tsx       a widget
    tools/
      create-issue.ts  an AI tool
  assets/
    icon.png           512×512
  README.md
  CHANGELOG.md
  metadata/            screenshots for the marketplace
```

### 2.1 Manifest (`spellbar.json`)

```jsonc
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/plugin-manifest.v1.json",
  "id": "acme.issues",                 // reverse-DNS style, unique in the marketplace
  "name": "Issues",
  "version": "1.2.0",
  "description": "Search and create issues.",
  "author": "acme",
  "license": "MIT",
  "icon": "assets/icon.png",
  "categories": ["developer-tools", "productivity"],
  "platforms": ["macos", "windows", "linux"],
  "engine": "^1.0.0",                  // compatible Spellbar API range
  "capabilities": {
    "network": ["api.example.com"],
    "clipboard": ["write"],
    "notifications": true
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
  ],
  "tools": [
    { "name": "create-issue", "title": "Create issue", "confirm": true }
  ]
}
```

The JSON Schema is [`schemas/plugin-manifest.v1.json`](../../schemas/plugin-manifest.v1.json),
published with the site and the SDK and used by editors, the CLI and CI. The app checks the
same shape and a few rules the schema cannot express, and reports every problem with the
path of the value (`commands[1].mode: unknown variant "viw", expected one of "view",
"no-view", "background", "tray"`):

- `manifestVersion` is the format version, `1` when left out; the app refuses others.
- `id` is lowercase reverse-DNS (`acme.issues`, at most 64 characters). Command, widget and
  tool `name`s are lowercase words joined by hyphens, unique within their kind; preference
  and argument names start with a letter and use letters, digits, `_` and `-`.
- `engine` is a semver range that must include the app's plugin API version (now 1.0.0);
  `platforms` defaults to all three; `categories` come from a fixed list (`developer-tools`,
  `productivity`, `system`, `web`, …, `other`).
- `icon` and command `icon`s are PNG or SVG paths inside the plugin folder.
- Commands take at most three `arguments` (`text`, `password` or `dropdown` with
  `options`), and only `view` and `no-view` commands take any. Only `background` and `tray`
  commands have an `interval` (a whole number with `s`, `m`, `h` or `d`, at least `1m`).
- Unknown keys are errors, so a typo never goes unnoticed.

### 2.2 Command modes

| Mode | Behaviour |
| --- | --- |
| `view` | Pushes a view (List, Grid, Detail, Form) onto the bar. |
| `no-view` | Runs, optionally shows a toast or HUD, and closes. |
| `background` | Runs on an interval (minimum 1 minute) or on demand; no UI. Can update its root search subtitle. |
| `tray` | Renders a menu in the macOS menu bar, the Windows notification area or the Linux status notifier. |

### 2.3 Preferences

Types: `text`, `password`, `checkbox`, `dropdown`, `number`, `file`, `directory`, `app`.
Plugin-level and command-level; a command's preference cannot reuse a plugin preference's
name. Each has a `name`, `title`, optional `description`, `placeholder`, `required` and
`default` (a string, a boolean for `checkbox`, a number for `number`, one of the `options`
for `dropdown`; `password` has none); a `checkbox` may have a `label`. Missing required
values open an onboarding form before the command runs; the values can be changed later in
Settings › Extensions. `password` values are stored in the OS keychain, or where there is
none in a file only the user can read. `getPreferenceValues()` returns the plugin's and the running command's values
by name.

## 3. Capabilities

Capabilities are declared in the manifest, shown before install and enforced by the broker.

| Capability | Example | Grants |
| --- | --- | --- |
| `network` | `["api.github.com", "*.example.org"]` | HTTP(S) and WebSocket to those hosts only. |
| `fs.read` / `fs.write` | `["~/Documents/**/*.md"]` | File access inside those globs. The plugin's own data folder is always allowed. |
| `clipboard` | `["read", "write"]` | Read or write the clipboard. Reading history is a separate `clipboard.history`. |
| `shell` | `[{ "cmd": "git", "args": "^(status\|log)( .*)?$" }]` | Run listed executables with arguments matching the pattern. |
| `selection` | `true` | Read the user's selected text in the frontmost app. |
| `apps` | `true` | List installed apps and the frontmost app. |
| `windows` | `true` | Read and move windows. |
| `notifications` | `true` | Show OS notifications. |
| `system.stats` | `true` | Read how busy the computer is: CPU use, memory, network throughput (`getSystemStats()`, and `spellbar.system.stats()` in canvas widgets). |
| `ai` | `true` | Call the local model. |
| `ai.tools` | `true` | Offer tools to the model (each still checked against the plugin's other capabilities). |
| `oauth` | `["github.com"]` | Run an OAuth PKCE flow with that provider via a loopback redirect. |

Rules:

- Toasts, HUDs, navigation, the plugin's own storage and cache need no capability.
- An update that adds or widens a capability is installed but disabled until the user
  approves the change. Narrowing never asks.
- The first time a command the user started uses a declared capability that was not decided
  yet, the bar asks: Don't Allow, Always Allow or Allow Once. Background runs never ask; they
  are refused until the user decided.
- Users can revoke any capability; the plugin then gets a typed `PermissionDenied` error.
- `shell` and broad `fs` grants are shown with a warning and need maintainer sign-off in the
  marketplace.

### 3.1 Privacy dashboard (EXT-11)

Settings › Privacy, also opened by "Privacy Dashboard" in root search, shows what plugins may
do, what they did and what they keep, and the data Spellbar keeps itself. Nothing on it leaves
the computer.

- **Per plugin**: each capability with what the manifest declares beside what the user
  granted, its state (allowed, asks first, revoked) and when it was last used and last
  allowed. Plugins that are no longer installed stay listed while the audit log or the
  approvals know them.
- **Storage**: the bytes of the plugin's `LocalStorage` and cache.
- **Schedule**: each background and tray command with its interval, its next run and its last
  run since the app started (when, how long, and why it failed).
- **Audit log**: the broker's decisions, newest first, filtered by plugin, capability and
  period, 100 at a time with older pages on request. Web requests show method, host, status
  and the size of the answer; bodies are never logged. The log can be exported as a JSON
  array, oldest first.
- **Actions**: revoke a capability (or ask again), clear a plugin's data (its `LocalStorage`
  and cache; preferences and approvals stay, and a running plugin starts with a fresh
  runtime), turn a plugin off or on (`[plugins] disabled` in `settings.toml`: its commands
  leave root search, background and tray commands stop and its tray icon goes), and forget
  the approvals of a plugin that is gone.
- **Spellbar's data**: clipboard history, the file index, ranking (what Spellbar learned from
  picks), search history and remembered argument values, each with its entry count and size
  and a way to clear it after a confirmation (the file index is read again from scratch).

## 4. SDK (`@spellbar/api`)

### 4.1 Components

| Component | Purpose |
| --- | --- |
| `List`, `List.Section`, `List.Item`, `List.EmptyView`, `List.Dropdown` | Searchable list with sections, accessories (text, tag, date, icon), optional detail pane, filtering on or off, pagination. |
| `List.Item.Detail`, `Detail.Metadata.*` | Markdown detail with a metadata side panel. |
| `Grid`, `Grid.Section`, `Grid.Item` | Image or color tiles, configurable columns, aspect ratio and fit. |
| `Detail` | Full Markdown view (code, tables, images, math) with metadata. |
| `Form` and fields (`TextField`, `PasswordField`, `TextArea`, `Checkbox`, `Dropdown`, `DatePicker`, `TagPicker`, `FilePicker`, `Separator`, `Description`) | Forms with validation, drafts and stored values; see 4.1.1. |
| `ActionPanel`, `ActionPanel.Section`, `ActionPanel.Submenu` | Actions for the selected item; first runs on ↵, second on ⌘↵. |
| `Action` and presets (`Copy`, `Paste`, `Open`, `OpenWith`, `OpenUrl`, `Reveal`, `Trash`, `Push`, `SubmitForm`, `CreateSnippet`, `CreateQuicklink`) | Common actions with standard shortcuts. |
| `Tray`, `Tray.Item`, `Tray.Section`, `Tray.Submenu` | Tray menu commands. |
| `Widget.*` templates | See section 5. |

#### 4.1.1 Forms

A `Form` renders to the protocol's Form view, the same one built-in commands such as "Create
Snippet" use:

- **Fields.** `TextField`, `PasswordField`, `TextArea` (with `monospace` for code and
  snippets), `Checkbox` (with a `label` beside the box), `Dropdown` (options, optionally in
  titled sections; with a `placeholder` it may stay empty), `Description` (read-only text)
  and `Separator`. Input fields have a stable `id`, a `title` (the label), optional `info`
  (a hint under the field) and `placeholder`, a default value and `required`.
- **Pickers.** `DatePicker` asks for a day (`type="date"`, the default) or a day and a time
  (`type="dateTime"`, also `Form.DatePicker.Type.DateTime`) with the system's date input.
  `TagPicker` chooses any number of `Form.TagPicker.Item`s, shown as removable chips with a
  menu of the rest (⌫ takes back the last one). `FilePicker` opens the system's file dialog:
  files, or folders with `canChooseDirectories`, one or several with
  `allowMultipleSelection`; ↵ on its button opens the dialog. Plugin preferences of type
  `file` and `directory` show as file pickers in Settings.
- **Values.** The bar keeps what the user enters, so re-rendering the form (for example when
  data loads) never loses input; fields the user has not touched take the new defaults.
  Values are passed to actions as an object keyed by field ID: strings for text fields,
  text areas and dropdowns, booleans for checkboxes, a `Date` (or `null`) for date pickers,
  and lists of strings for tag pickers (option values) and file pickers (absolute paths). In
  the protocol a date is local time text, `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`; the SDK turns it
  into a `Date` before `onSubmit` runs. The host checks that dates exist, that tags are
  options and that paths are absolute and came from the picker.
- **Submitting.** The first action submits: ⌘↵ in any field, ↵ in a single-line field. The
  bar and then the host check required fields before the plugin's handler runs. Other actions
  are listed in the action panel and receive the values unchecked, so "Discard" or "Delete"
  work on a half-filled form.
- **Validation.** A handler rejects input by returning errors per field ID plus an optional
  message for the whole form. The bar shows each error under its field, announces it, moves
  focus to the first invalid field and keeps the form open.

### 4.2 Host APIs

- **UI feedback**: `showToast` (animated, success, failure, with actions), `showHud`,
  `confirm` (alert with destructive style), `closeBar`, `popToRoot`, `clearSearch`.
- **Navigation**: `useNavigation()` → `push`, `pop`; `launchCommand` with arguments and context.
- **Data**: `storage` (async key-value), `cache` (sync, size-limited), `environment`
  (paths, appearance, launch type, development flag).
- **System**: `clipboard`, `getSelectedText`, `getFrontmostApp`, `getApplications`, `open`,
  `reveal`, `trash`, `windows`, `notifications` — each gated by its capability.
- **Network**: standard `fetch` and `WebSocket`, gated by `network`.
- **AI**: `ai.ask(prompt, options)` returning a stream; `useAI` hook.

Available now:

- Components: `List` (sections, items with accessories and detail, `EmptyView`, `Dropdown`
  as search bar accessory, `onSearchTextChange`, `onSelectionChange`, `pagination`), `Grid`
  (the same, without the detail pane), `Detail` with `Metadata`, `Form` with `TextField`,
  `PasswordField`, `TextArea`, `Checkbox`, `Dropdown`, `DatePicker`, `TagPicker`,
  `FilePicker`, `Description` and `Separator`, `ActionPanel` with sections, `Action` and the
  presets `Copy`, `Paste`, `OpenUrl`, `Open`, `Reveal`, `Push`, `Pop` and `SubmitForm`, and
  `Tray`.
- **Selection.** `onSelectionChange(id)` runs with the selected row's ID (`null` when the
  list is empty) when a list or grid opens and whenever the selection moves. The bar reports
  at most every 100 ms while the user holds an arrow key and always sends the row it stopped
  on; the app drops repeats of the same row.
- **Pagination.** `pagination={{ hasMore, onLoadMore, pageSize }}` on a `List` or `Grid`
  loads rows in pages: the bar calls `onLoadMore` when the user scrolls within a few rows of
  the end, or moves the selection there, while `hasMore` is true and no page is on its way.
  Render the new rows after the old ones (the selection stays on its row) and set
  `isLoading` while a page loads. A page that adds no rows stops the loading until the search
  text changes, so a wrong `hasMore` cannot loop. Filtering lists filter the rows loaded so
  far. Built-in clipboard history loads its clips 100 at a time the same way.
- **Late toasts.** A `Toast` changed after the action that showed it returned (for example
  `toast.style = Toast.Style.Success` when a slow request ends) updates the bar's toast while
  the bar shows one of the plugin's views; when the bar is hidden or the view closed it shows
  as a HUD instead. `hideToast` clears it.
- APIs: `showHud`, `showToast` (returns a `Toast` whose `style`, `title` and `message` can be
  changed), `hideToast`, `confirmAlert`, `closeBar`, `popToRoot`, `Clipboard.copy`,
  `Clipboard.paste`, `Clipboard.readText`, `getSelectedText`, `open`, `reveal`, `fetch`,
  `launchCommand`, `updateCommandMetadata`, `getPreferenceValues`, `environment`,
  `LocalStorage`, `Cache` and `getSystemStats` (`system.stats`).
- **System load.** `getSystemStats()` answers `{ timestamp, cpu: { usage }, memory: { used,
  total }, network: { receivedPerSecond, transmittedPerSecond, receivedTotal,
  transmittedTotal } }` (bytes; a part is `null` where the OS cannot be read). One sampler in
  the app serves every plugin: readings less than a second apart are the same reading, and
  CPU use and network rates are measured since the reading before, so plugins keep their own
  history for charts. Loopback interfaces do not count.
- Hooks: `useNavigation`, `usePromise`, `useFetch`, `useLocalStorage`, `usePreferences`,
  `useCachedState`.

A call the broker refuses rejects with an error whose `code` is `PermissionDenied`.
`fetch` follows no redirects (the broker approved the host asked for, not the one a redirect
names) and reads at most 10 MB.
- **Hooks** (`@spellbar/api/hooks`): `usePromise`, `useCachedPromise`, `useFetch`, `useForm`,
  `useStorage`, `useCachedState`, `useFrecencySorting`, `useExec`.
- **OAuth**: `oauth.pkce({ provider, clientId, scopes })` with token storage and refresh.

### 4.3 Runtime constraints

- ES2023 JavaScript in QuickJS; no Node built-ins. Pure-JS npm packages are bundled; packages
  that need Node APIs must use the SDK equivalents. A command is the default export of
  `dist/<command>.js`, called with `{ command, arguments }`; the only modules it can import
  are `@spellbar/api`, `react` and `react/jsx-runtime`, which the plugin host provides (one
  React per plugin runtime). Bundles mark the three as external.
- Each plugin has a runtime of its own in the plugin host; plugins share nothing.
- Default limits per plugin: 64 MB heap, 1 MB of JavaScript stack, 200 ms of continuous CPU
  before an interrupt (time spent waiting for host APIs does not count), 10 seconds for a
  command run or an action (all overridable by the user, not by the plugin). A plugin that
  exceeds them fails with a message in the bar; one that runs out of memory starts with a
  fresh runtime next time.
- A plugin whose calls crash the plugin host 3 times within 10 minutes is disabled until the
  user enables it again; other plugins keep running in the restarted host.
- Plugins are unloaded when their views close and no background work is scheduled.

## 5. Widgets

Widgets show live information without opening a command. A plugin declares them under
`widgets` in its manifest; Spellbar ships built-in ones too (clock and world clock, today's
calendar, timers and stopwatches, recent clipboard items, system stats). The guide for
authors is `docs/guide/plugins/widgets.md`.

| Surface | Where | Notes |
| --- | --- | --- |
| Bar row | Above the results while the query is empty and no scope is active | Up to 12 placements on a 12-column row that scrolls sideways; ↑ from the first result enters it, ←/→ and Tab move, ↵ runs the first action (⌘/Ctrl+↵ the second), ↓ or Esc leave. The last tile, **Edit**, opens customize mode. |
| Desktop | A borderless, transparent window per widget, kept below other windows or as a normal window | Positions snap to a 16 px grid and are remembered per display layout. Locked widgets are click-through; **Unlock Desktop Widgets** makes them movable again. Resizing switches between the widget's declared sizes. |
| Dock | A slim strip on a screen edge (any of the four) | Holds small widgets; auto-hide leaves a 6 px sliver that reveals it on hover. |

**Customize mode** (the **Customize Widgets** command or the Edit tile) is a keyboard-first
editor: ←/→ select, ⌥←/→ move, S cycles the size, ⌫ removes, ↓ opens the gallery of every
available widget, D pins the selection to the desktop, K adds it to the dock, ↵ saves and
Esc cancels. The layout lives in `widgets.toml` (see the architecture spec, §8.1).

**Templates** (rendered natively, themed, accessible): `Stat`, `Tiles`, `Gauge` (ring, bar),
`Chart` (sparkline, line, bar), `List`, `Clock`, `Timers`, `Image`, `Text`, `Empty`.
Sizes: small (3 columns), medium (6), large (12). Widgets and list items can have actions;
actions run like a command's (a pushed view opens in the bar). Widgets have their own
preferences and share the plugin's storage.

**Canvas widgets** render custom HTML/CSS/JS from the plugin folder in a sandboxed iframe
(`sandbox="allow-scripts"`: an opaque origin, no same-origin access, no popups, no forms)
served over the `widget-canvas:` scheme with a strict CSP (`connect-src 'none'`, no remote
scripts, styles, frames or images), `X-Content-Type-Options: nosniff`, no referrer and a
restrictive `Permissions-Policy`. The page talks to the app only through `window.spellbar`, a
`postMessage` bridge the app injects: storage, preferences, environment, `open`, `fetch`,
which goes through the capability broker and so works only for hosts in the plugin's
`network` capability, and `system.stats()`, which needs `system.stats`. Guards: timers are
clamped and `requestAnimationFrame` is capped at 30 fps and paused while the widget is off
screen; a widget that stops answering for 10 s, floods the bridge or uses more than 64 MB of
heap (where the engine reports it) is stopped and shows **Restart**. Canvas widgets exist for visuals templates can't express (custom charts,
art, games) and are reviewed more strictly.

Widgets render again on their declared interval (minimum 1 minute; row widgets older than
10 seconds also when the bar opens), when placed, resized or when their state changes, and on
demand (↵ on a widget without actions).

## 6. Developer experience (`@spellbar/cli`)

`@spellbar/cli` installs the `spellbar-plugin` command (not `spellbar`, which is the app's own
command line). Every command takes the plugin folder as its argument (default: the folder
with `spellbar.json` at or above the current one); problems print as `<file>: <path>: <reason>`
and make the command exit with 1.

| Command | Does |
| --- | --- |
| `spellbar-plugin create [folder]` | Scaffolds from a template: `list`, `detail`, `form`, `no-view`, `background`, `tray`, `widget` (a template widget) or `canvas-widget` (a canvas page with its bridge types). Asks for what `--name`, `--id`, `--author`, `--description`, `--template` and `--title` leave out, or nothing with `--yes`. Writes the manifest, `package.json`, `tsconfig.json`, `biome.json`, README, CHANGELOG, a 512 px icon, the command and its test. Inside this repository's workspace it links `@spellbar/api` and `@spellbar/cli` from it. |
| `spellbar-plugin dev` | Builds on save (esbuild, with source maps), registers the folder with the running app over the control socket (see the architecture spec, §6.3), reloads only this plugin after each build and streams its `console` output and errors, mapped back to `src/`. An open view of the plugin renders again in place; one that cannot (pushed views, a plugin that no longer loads) closes and the bar goes back with a toast. Leaving `dev` unloads the folder. |
| `spellbar-plugin build` | Validates `spellbar.json` against `schemas/plugin-manifest.v1.json` plus the rules the app applies (engine range, icon, intervals, arguments, preferences), then bundles each command into `dist/<name>.js`: ESM, `@spellbar/api`, `react` and `react/jsx-runtime` left as imports, Node built-ins refused. Capabilities used without a declaration are warnings. |
| `spellbar-plugin lint` | The checks of `build`, Biome over `src/` and the manifest, the icon (a 512 x 512 PNG or square SVG; 256 px at least), a README, `fetch` hosts outside `capabilities.network`, capabilities used but not declared or declared but unused (in `src/` and in canvas widgets' scripts), imports of Node built-ins or unbundleable packages, and `eval`. |
| `spellbar-plugin test` | Vitest over `src/**/*.test.ts[x]`. `@spellbar/api/testing` renders a command against a mock host (`render`, `run`) and records toasts, HUDs, clipboard, storage, requests and navigation; views can be searched, their actions invoked and forms submitted. |
| `spellbar-plugin pack` | Builds, then writes `<id>-<version>.spellbar` (§7.2) and prints its SHA-256. Publishing is not part of it. |

Not built yet: templates for AI tools, `spellbar-plugin submit` (checks everything,
then opens a pull request to the official marketplace) and `spellbar-plugin marketplace init`
(a `spellbar-marketplace.json` for a marketplace of your own).

## 7. Sources and marketplaces

Plugins and themes can come from three places. Every plugin, wherever it comes from, runs in
the same sandbox and gets only the capabilities the user approved (section 3).

| Source | Example | Trust shown to the user |
| --- | --- | --- |
| **Official marketplace** | Built into the app; lives in this repository | "Official": reviewed by maintainers, built by our CI, signed attestation |
| **Added marketplace** | Any git repository (GitHub shorthand `owner/repo`, an HTTPS or SSH git URL) or a local folder | The marketplace's name and "Not reviewed by Spellbar" |
| **Direct install** | One plugin from a git repository, a local folder, or a `.spellbar` bundle file | "Installed from <source>" |

### 7.1 Marketplaces

A marketplace is a git repository or folder with a `spellbar-marketplace.json` at its root:

```jsonc
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/marketplace.v1.json",
  "name": "acme-tools",                        // unique name, used as `plugin@acme-tools`
  "title": "Acme Tools",
  "owner": { "name": "Acme", "url": "https://example.com" },
  "description": "Plugins for Acme's internal services.",
  "plugins": [
    // A plugin stored in the marketplace repository itself.
    { "id": "acme.issues", "source": "./plugins/issues" },
    // A plugin in another GitHub repository, pinned to a tag and commit.
    { "id": "acme.timer", "source": { "type": "github", "repo": "acme/timer", "ref": "v1.4.0", "commit": "3f9c2e1…" } },
    // Any git host.
    { "id": "acme.wiki", "source": { "type": "git", "url": "https://git.example.com/wiki.git", "ref": "v2.0.1" } },
    // A prebuilt bundle with its checksum.
    { "id": "acme.reports", "source": { "type": "bundle", "url": "https://example.com/acme.reports-1.0.0.spellbar", "sha256": "…" } }
  ],
  "themes": [
    { "id": "acme.midnight", "source": "./themes/midnight" }
  ]
}
```

- **Adding one.** Settings → Extensions → Marketplaces → Add, or
  `spellbar marketplace add acme/spellbar-plugins` (also accepts any git URL or a local path).
  The app clones the repository with a built-in git implementation, so no git installation
  or account is needed. Private repositories work through the user's existing git
  credentials (credential helper or SSH agent).
- **Browsing.** Added marketplaces appear as tabs in the in-app store next to the official
  one. Search covers all of them; every listing shows which marketplace it comes from.
- **Updating.** Marketplaces are fetched on start and then daily (configurable, or manually).
  A changed entry offers a plugin update; auto-update can be turned on per marketplace.
- **Removing.** Removing a marketplace offers to uninstall its plugins or keep them as direct
  installs.
- **Managed setups.** An optional policy file can restrict which marketplaces may be added and
  pin the list, for companies that deploy Spellbar to many machines.

### 7.2 Plugin packages

Whatever the source, the app installs a **built package**: the plugin's `spellbar.json` plus the
bundled JavaScript and assets that `spellbar-plugin build` writes to `dist/`. The app never runs a build
step or package manager itself.

| Source type | Where the package comes from |
| --- | --- |
| Path in a marketplace or git repository | The `dist/` folder next to the plugin's `spellbar.json`, committed by the author (`spellbar-plugin build` keeps it reproducible) |
| GitHub repository | The release asset `<id>-<version>.spellbar` for `ref` if it exists, otherwise the committed `dist/` |
| Bundle URL or file | The `.spellbar` file (a zip of `dist/`), checked against `sha256` when given |
| Local folder | That folder: `spellbar.json`, `dist/` and assets; `spellbar-plugin dev` watches and rebuilds it |

A built package is laid out like this; the manifest's paths (icons) are relative to its
root, and command `<name>` is the module `dist/<name>.js`:

```
spellbar.json
dist/
  <command>.js
assets/
```

A `.spellbar` file (written by `spellbar-plugin pack`) is a zip of that layout plus, when present,
`README.md`, `CHANGELOG.md`, a `LICENSE` and `metadata/` (store screenshots); source maps and
dotfiles stay out. Entries are sorted, deflated and dated 1980-01-01, so the same build gives
the same bytes and the same SHA-256.

**Development folders.** `spellbar-plugin dev` loads a folder for as long as it runs. To keep
plugins loaded without it, and until direct installs exist, `settings.toml` lists plugins in
development under `[plugins] dev-folders`: a folder with `spellbar.json`, or a folder whose
subfolders hold plugins. Nothing is approved when they load: they ask on first use like any
plugin. A folder that cannot load appears in root search with its problems.
[`examples/plugins/hello`](../../examples/plugins/hello) and
[`examples/plugins/issues`](../../examples/plugins/issues) are such plugins; the
[getting-started guide](../guide/plugins/getting-started.md) builds one.

A git source pinned to `commit` must resolve to exactly that commit; a source with only `ref`
records the resolved commit at install time.

### 7.3 Installed state

Installed plugins are recorded in `plugins.lock` (TOML) in the config folder: id, source,
resolved commit or checksum, version, and the approved capabilities. The lock file is
plain text so it syncs with the rest of the configuration (SET-4): another machine with the
same config installs exactly the same plugins and asks only for capabilities that were never
approved there.

### 7.4 The official marketplace

The official marketplace is this repository. It is added by default, and its listings carry
the "Official" badge.

```
extensions/
  spellbar-marketplace.json  catalogue: in-repo plugins and pinned external plugins
  <id>/                      source of plugins maintained in this repository
themes/
  <id>/
```

**Submitting** stays a pull request. Authors either:

1. add the plugin's source under `extensions/<id>/`, or
2. add a catalogue entry that points at their own repository, pinned to a tag **and** a commit.

**Official catalogue rules.** The official `spellbar-marketplace.json` uses the format of
section 7.1 with these extra rules, which `pnpm marketplace:check` enforces:

- an in-repo plugin's source is exactly `"./<id>"` and its folder name equals the manifest's `id`;
  a theme's source is `"../themes/<id>"`;
- an external entry is a `github` or `git` source (HTTPS) with both `ref` and a full 40-character
  `commit`; `bundle` sources are not accepted, because CI must build from source;
- entries are sorted by `id`, and ids are unique across plugins and themes;
- an entry may carry `"maintainers": ["<github-login>", …]`, the people besides the
  repository owner who maintain it. The check writes them into a generated block of
  `.github/CODEOWNERS` (`--write-codeowners`) and fails when the two disagree. Other
  marketplaces may use the field too; the app ignores it.

An in-repo plugin folder holds its source, `spellbar.json`, `package.json`, `README.md` (with a
`## Permissions` section that names every capability), `CHANGELOG.md` (with a section for the
current version), `LICENSE` or a `license` in `package.json`, tests, the icon, one to six
landscape PNG screenshots at least 800 px wide in `metadata/`, and the committed `dist/`
(section 7.2), which must be byte-identical to a fresh build.

Both ways get the same review. CI (`.github/workflows/marketplace.yml`) runs
`pnpm marketplace:check`, which works the same on a laptop, for every changed plugin (all of
them when the catalogue tooling changes); an external entry is fetched at its pinned commit,
which must match `ref`, and checked like an in-repo one:

- catalogue and manifest schema validation, ID uniqueness, folder layout;
- licence check: the plugin and every runtime dependency must use one of the open-source
  licences listed in `extensions/CONTRIBUTING.md`, all compatible with the repository's MIT
  licence;
- `spellbar-plugin lint`, a TypeScript check and `spellbar-plugin test` (tests are required);
- a reproducible build: the package is built twice and both SHA-256 hashes must match (for
  external entries, from the pinned commit);
- a capability diff against the base branch, printed as Markdown for the pull request, with the
  labels `new-plugin`, `capabilities-widened`, `maintainer-review` and `checks-failed`;
- static checks: no minified or obfuscated source, no `eval` or `new Function`, no secrets,
  network requests only to hosts declared in `network`, no remote scripts in canvas pages, and
  size limits (256 KB per source file, 1 MB per command bundle, 5 MB per package, 2 MB per
  screenshot, 512 KB for the icon);
- asset checks: icon, screenshots, README, changelog.

A separate workflow (`marketplace-comment.yml`) posts the report as one pull request comment and
sets the labels, so code from a pull request never runs with write access.

A maintainer reviews. `CODEOWNERS` lets authors approve updates to their in-repo plugin;
new plugins, external commit bumps and widened capabilities always need a maintainer.

On merge, CI builds every changed plugin from source (never trusting a committed `dist/`),
records the SHA-256, creates a signed build attestation, uploads the `.spellbar` package to the
marketplace release, and regenerates `index.json` on GitHub Pages. The app reads the official
catalogue from that index (fast, no clone needed) and verifies hash and attestation before
installing. The marketplace web page is generated from the same index.

Policies (naming, quality bar, review times, removal, reporting a malicious plugin) are in
[`extensions/CONTRIBUTING.md`](../../extensions/CONTRIBUTING.md). The first plugins in the
official marketplace are maintained in this repository and double as examples of the API:
`spellbar.github`, `spellbar.feeds`, `spellbar.system-monitor`, `spellbar.convert` and
`spellbar.tips`.

### 7.5 Direct installs

`spellbar plugin install <source>` or Settings → Extensions → Install from…:

- `github:owner/repo[@ref]` or `owner/repo[@ref]`
- `git+https://host/path.git[#ref]` or an SSH git URL
- `./path/to/plugin` (a folder with `spellbar.json`)
- `./plugin.spellbar` (a bundle file)

Direct installs show their source in Settings and the privacy dashboard, update from the same
source on request (or automatically if enabled), and follow the same capability rules.

### 7.6 Security model across sources

- The sandbox and capability broker are the security boundary. Review and signatures add
  confidence; they are not what keeps a plugin contained.
- The install dialog always shows: source and trust level, the capabilities requested (with
  warnings for `shell`, broad `fs` and `network` to any host), and the package's commit or
  checksum.
- Plugin IDs are unique per source. If two sources offer the same ID, the user chooses which
  one to install; the installed one is pinned to its source and never silently replaced by
  another source.
- An update from any source that widens capabilities is installed disabled until approved.
- Official listings can be revoked: the index carries a deny list that disables a known-bad
  version wherever it was installed from.

## 8. Protocol adapters (EXT-9)

For users with existing scripts, Spellbar accepts four plain protocols without writing a plugin:

| Adapter | Contract |
| --- | --- |
| Script commands | A script with an `@spellbar.` comment header (`title`, `mode`, `icon`, `argument1..3`, …); see the [script commands guide](../guide/script-commands.md). |
| JSON list script | Executable prints `{ "items": [...] }` with title, subtitle, arg, icon. |
| JSON-RPC | Long-running process speaking JSON-RPC 2.0 over stdio (`query`, `action`). |
| dmenu | `spellbar choose` (alias `spellbar dmenu`) reads choices from stdin and prints the selection; see [architecture](architecture.md#31-deep-links-and-the-command-line). |

Script-based adapters run outside the sandbox and are labelled as such; they are local only and
not accepted in the marketplace.
