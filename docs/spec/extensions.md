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
    {
      "name": "create-issue",
      "title": "Create Issue",
      "description": "Files an issue in the team's tracker. Use it when the user asks to report a bug.",
      "input": {
        "type": "object",
        "properties": { "title": { "type": "string" }, "body": { "type": "string" } },
        "required": ["title"]
      },
      "capabilities": ["network"],
      "approval": "ask"
    }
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
- A tool has a `description` for the model, an `input` JSON Schema of `"type": "object"`
  (no input when left out), the keys of the plugin's capabilities it uses (each must be
  declared), and an `approval` of `ask`, `ask-once` (the default) or `allow`; `"confirm":
  true` is the same as `"approval": "ask"`. Plugins with tools declare `ai.tools`.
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
none in an encrypted file whose key only the user can read; the form then says so. `getPreferenceValues()` returns the plugin's and the running command's values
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
- An update that adds or widens a capability installs only once the user agreed to what is
  new in the update dialog (section 7.6); automatic updates leave it for the user. Narrowing
  never asks.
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
  and the size of the answer; bodies are never logged. Identical allowed requests within an
  hour are one row with their count and when they began and last came (a polling widget
  leaves one row an hour), in the log file and in the export too. The log can be exported as
  a JSON array, oldest first.
- **Actions**: revoke a capability (or ask again), clear a plugin's data (its `LocalStorage`
  and cache; preferences and approvals stay, and a running plugin starts with a fresh
  runtime), turn a plugin off or on (`[plugins] disabled` in `settings.toml`: its commands
  leave root search, background and tray commands stop and its tray icon goes), and forget
  the approvals of a plugin that is gone.
- **Model tools**: every tool the on-device model may call (Spellbar's own, plugins' and MCP
  servers'), who offers it, what it reaches, when it was last called and its approval, which
  can be changed in place. Each call is in the audit log under `ai.tools`, with the tool's
  title and its owner (`spellbar`, the plugin's ID or `mcp:<server>`).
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
- **AI**: `AI.ask(prompt, options)`, `AI.stream(prompt, options)` and the `useAI` hook, with
  the model the user chose for the `extensions` feature.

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
  `LocalStorage`, `Cache`, `getSystemStats` (`system.stats`), `WebSocket`, `OAuthClient` and
  `AI` with `useAI`.
- **WebSocket.** The app holds each connection (tungstenite, TLS with the system's
  verifier) and the plugin reads with `websocket.receive`, a call that waits up to 20 s for
  something to arrive; sends are queued in the SDK so they arrive in order. Limits: 8 open
  connections per plugin, 1 MB per message, 1024 unread events before the app closes the
  connection with 1008. The broker checks `network` for the host on connect, and the audit log
  records it with the method `WEBSOCKET` and status 101.
- **OAuth.** `oauth.authorize` runs the authorization code flow with PKCE (S256) and a
  loopback redirect (RFC 8252 §7.3) in the app: it opens the sign-in page, waits up to five
  minutes on `127.0.0.1:<random port>/oauth/callback`, checks `state`, trades the code at the
  token URL and keeps the tokens in the credential store as `<plugin>/oauth/<provider>`, for
  that client ID. `oauth.tokens` refreshes expired tokens on the way; a refused refresh signs
  the plugin out. The sign-in and token URLs must be https on the provider's host or below it,
  and only a command the user started (or its view in the bar) can open the browser. Clearing
  a plugin's data signs it out.
- **AI.** `ai.ask` starts an answer through `AiRuntime::generate` with the feature
  `extensions` (so the user's provider choice for it applies), and `ai.next` waits for what
  arrived, joined into one piece. Up to 4 answers per plugin at once; prompts up to 64 KB.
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
- **OAuth**: `new OAuthClient({ provider, authorizeUrl, tokenUrl, clientId, scope })` with
  `tokens`, `authorize`, `accessToken`, `refresh` and `signOut`; tokens in the keychain.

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

### 4.4 AI tools (AI-5)

A tool is a typed function Spellbar's AI model (on-device unless the user picked a provider)
may call in chat. It is declared in the manifest's `tools` (§2.1) and implemented in
`src/tools/<name>.ts`, built to `dist/tools/<name>.js`:

```ts
import { defineTool } from "@spellbar/api";

export default defineTool<{ title: string; body?: string }>({
  async run({ title, body }) {
    const issue = await createIssue(title, body ?? "");
    return { url: issue.url }; // any JSON value, or a string
  },
});
```

- The model sees the tool's `description` and `input` schema under a name made of the last
  part of the plugin's ID and the tool's name (`issues_create_issue`). Its arguments are
  checked against the schema before the tool runs; a mismatch goes back to the model as an
  error, as does an `Error` the tool throws.
- A tool runs in the plugin host like a background command: it has no UI, can never ask for
  a capability itself, and gets only `ai.tools` and the capabilities it lists. Others are
  refused. Results longer than 12,000 characters are cut.
- Calls follow the tool's approval, which the user can change in Settings › AI › Tools and on
  the privacy dashboard: **Always ask**, **Ask once per chat**, **Allow** or **Off**. A call
  that asks shows a card in the chat with the arguments and Allow Once, Always Allow and
  Don't Allow. When the plugin's `ai.tools` or a listed capability has not been approved
  yet, the card asks for it too ("Issues may connect to api.example.com") and allowing the
  call approves them, as Settings › Extensions would; a capability the user turned off
  removes the tool.
- `spellbar-plugin create --template ai-tool` starts a plugin with one tool and its test.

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
| `spellbar-plugin create [folder]` | Scaffolds from a template: `list`, `detail`, `form`, `no-view`, `background`, `tray`, `widget` (a template widget), `canvas-widget` (a canvas page with its bridge types) or `ai-tool` (a tool for the model, `src/tools/<name>.ts`). Asks for what `--name`, `--id`, `--author`, `--description`, `--template` and `--title` leave out, or nothing with `--yes`. Writes the manifest, `package.json`, `tsconfig.json`, `biome.json`, README, CHANGELOG, a 512 px icon, the command and its test. Inside this repository's workspace it links `@spellbar/api` and `@spellbar/cli` from it. |
| `spellbar-plugin dev` | Builds on save (esbuild, with source maps), registers the folder with the running app over the control socket (see the architecture spec, §6.3), reloads only this plugin after each build and streams its `console` output and errors, mapped back to `src/`. An open view of the plugin renders again in place; one that cannot (pushed views, a plugin that no longer loads) closes and the bar goes back with a toast. Leaving `dev` unloads the folder. |
| `spellbar-plugin build` | Validates `spellbar.json` against `schemas/plugin-manifest.v1.json` plus the rules the app applies (engine range, icon, intervals, arguments, preferences), then bundles each command into `dist/<name>.js` (template widgets into `dist/widgets/`, AI tools into `dist/tools/`): ESM, `@spellbar/api`, `react` and `react/jsx-runtime` left as imports, Node built-ins refused. Capabilities used without a declaration are warnings. |
| `spellbar-plugin lint` | The checks of `build`, Biome over `src/` and the manifest, the icon (a 512 x 512 PNG or square SVG; 256 px at least), a README, `fetch` hosts outside `capabilities.network`, capabilities used but not declared or declared but unused (in `src/` and in canvas widgets' scripts), imports of Node built-ins or unbundleable packages, and `eval`. |
| `spellbar-plugin test` | Vitest over `src/**/*.test.ts[x]`. `@spellbar/api/testing` renders a command against a mock host (`render`, `run`) and records toasts, HUDs, clipboard, storage, requests and navigation; views can be searched, their actions invoked and forms submitted. |
| `spellbar-plugin pack` | Builds, then writes `<id>-<version>.spellbar` (§7.2) and prints its SHA-256. Publishing is not part of it. |
| `spellbar-plugin marketplace init` | Writes a `spellbar-marketplace.json` (`--name`, `--title`, `--owner`). |
| `spellbar-plugin marketplace check` | Checks `spellbar-marketplace.json` against `schemas/marketplace.v1.json` and the app's rules, and every plugin it lists (manifest, ID, built `dist/`). |
| `spellbar-plugin marketplace build` | Builds and packs every plugin (in-repository paths from source; external git sources cloned at their pinned commit with the system's git, which CI has; bundles downloaded and checked against `sha256`), then writes the catalogue: `<out>/index.json`, `packages/<id>-<version>.spellbar`, `assets/<id>/` (icon, README, screenshots). With `--key` (or `SPELLBAR_MARKETPLACE_KEY`, the key file's contents) it signs `index.json` and writes each package's build attestation. Options: `--out` (default `marketplace-dist`), `--package-url` (where packages will be served; default `packages/` beside `index.json`), `--repository`, `--commit` (default `git rev-parse HEAD`), `--builder` (the CI run's URL), `--generated`, `--no-build`. The catalogue is validated against `schemas/catalogue.v1.json` before it is written. |
| `spellbar-plugin marketplace keygen <prefix>` | Writes a minisign key pair, `<prefix>.key` (secret, unencrypted) and `<prefix>.pub`. |
| `spellbar-plugin marketplace sign <file>` / `verify <file>` | Signs a file (`<file>.minisig`, `--comment` sets the trusted comment) or checks a signature (`--pub`). The signatures are minisign's own format: `minisign -Vm` checks them too. |
| `spellbar-plugin marketplace diff <old> <new>` | Compares two catalogues: plugins added, removed and updated, and capabilities that widened, for review (`--json` for CI labels). |

Not built yet: `spellbar-plugin submit` (checks everything, then opens a pull request to the
official marketplace).

## 7. Sources and marketplaces

Plugins can come from three places. Every plugin, wherever it comes from, runs in the same
sandbox and gets only the capabilities the user approved (section 3).

| Source | Example | Trust shown to the user |
| --- | --- | --- |
| **Official marketplace** (`spellbar`) | Built into the app; lives in this repository | "Reviewed by Spellbar": reviewed by maintainers, built by our CI, signed catalogue and build attestation |
| **Added marketplace** | Any git repository (GitHub shorthand `owner/repo`, an HTTPS or SSH git URL) or a local folder | The marketplace's title and "not reviewed by Spellbar" |
| **Direct install** | One plugin from a git repository, a local folder, or a `.spellbar` package | "Installed straight from its source. Nobody reviewed it." |

The store lives in **Settings › Store** (the Store command in root search opens it):
marketplace tabs, search over every marketplace, a category filter, a page per plugin
(README rendered as Markdown, screenshots, what it can do, commands, source, licence), and
**Manage** (add, refresh, remove marketplaces; automatic updates per added marketplace;
install from a source). **Settings › Extensions** shows where each installed plugin came from,
pinned to which commit or checksum, and offers Update and Uninstall.

Links: `spellbar://store` opens the store, `spellbar://store/<marketplace>` a marketplace's
tab and `spellbar://store/<marketplace>/<plugin-id>` a plugin's page. Websites can link to a
plugin this way; nothing installs without the dialog below.

**Network.** The app fetches nothing for the store on its own: the official catalogue is
fetched the first time the user opens the store in a session, added marketplaces when they are
added or refreshed (by hand, or once a day while the app runs), packages when the user installs
or updates. HTTPS only (no plain `http://`), through the system's proxy settings
(`HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY`) and certificate store, with a `Spellbar/<version>`
user agent. Downloads go to the cache folder (`store/`) and are checked before anything is
unpacked into the data folder (`plugins/<id>/`).

### 7.1 Marketplaces

A marketplace is a git repository or folder with a `spellbar-marketplace.json` at its root
(JSON Schema: [`schemas/marketplace.v1.json`](../../schemas/marketplace.v1.json)):

```jsonc
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/marketplace.v1.json",
  "name": "acme-tools",                      // 2-40 characters: a-z, 0-9 and inner "-"; links use it
  "title": "Acme Tools",
  "description": "Plugins for Acme's internal services.",
  "owner": { "name": "Acme", "url": "https://example.com", "email": "tools@example.com" },
  "homepage": "https://example.com/spellbar",
  "plugins": [
    // A plugin in the marketplace's own repository, read at the marketplace's commit.
    // maintainers: who looks after it besides the owner (user names on the git host); the app
    // ignores it, the official marketplace generates CODEOWNERS from it.
    { "id": "acme.issues", "source": "plugins/issues", "categories": ["productivity"], "featured": true,
      "maintainers": ["octo-dev"] },
    // A plugin in another GitHub repository: ref and commit both, the commit wins.
    { "id": "acme.timer", "source": { "type": "github", "repo": "acme/timer", "ref": "v1.4.0", "commit": "3f9c2e1a…" } },
    // Any git host, optionally a folder in it.
    { "id": "acme.wiki", "source": { "type": "git", "url": "https://git.example.com/wiki.git", "ref": "v2.0.1", "commit": "9a8b7c6d…", "path": "plugin" } },
    // A package someone built, with its checksum.
    { "id": "acme.reports", "source": { "type": "bundle", "url": "https://example.com/acme.reports-1.0.0.spellbar", "sha256": "5d41402a…" } }
  ],
  // Themes (section 7.8): one theme.json each, from the same kinds of source; a bundle source
  // is the theme.json itself with its checksum.
  "themes": [{ "id": "acme.night", "source": "themes/night", "maintainers": ["octo-dev"] }],
  // Versions to block wherever they were installed from this marketplace.
  "revoked": [{ "id": "acme.wiki", "versions": "<2.0.1", "reason": "Sends the wiki token to a third party" }]
}
```

Rules the app and `spellbar-plugin marketplace check` apply alike:

- `name`, `title` and `owner.name` are required. `spellbar`, `official`, `local` and `direct`
  cannot be the name of an added marketplace, and two added marketplaces cannot share one.
  The one exception is a copy of the official marketplace (a fork or a checkout of this
  repository, whose file is named `spellbar`): it is added as `spellbar-copy`, titled
  "<title> (copy)", and shows like any added marketplace, not reviewed, so contributors can
  browse and install from their branch exactly as users will.
- Plugin IDs are unique within a marketplace.
- A path `source` is relative to the repository's root: no leading `/`, no `..`, no `.`
  segments (`./plugins/issues` is accepted and means `plugins/issues`).
- A `github` or `git` source **must** pin `commit` (40 hex digits); `ref` is for people. When the
  ref resolves to another commit, the entry is refused, never silently moved. URLs are
  `https://` (or `ssh://`, `git@host:path` for private hosts).
- A `bundle` source needs an `https://` URL (a relative path in a local folder marketplace) and
  its `sha256` (64 lowercase hex digits).
- `categories` add to the plugin's own; `featured` lists it first.
- `maintainers` (plugins and themes) are user names of the git host: letters, digits and
  single inner hyphens, without `@`, each at most once. The app does not use them.
- `signOffs` (plugins) records a maintainer's sign-off for a broad capability the plugin
  needs: `network`, `fs.read`, `fs.write`, `shell` or `clipboard.history`, each with a
  non-empty reason, for example `{ "network": "Fetches the feeds at the addresses the user
  enters." }`. The marketplace check stops warning about a broad grant that has one and warns
  about a sign-off the plugin no longer needs; the capability diff shows the reason. A later
  update that widens the capability is still labelled for review. The app does not use it.

**Adding one.** Settings › Store › Manage › Add a Marketplace takes:

| Typed | Means |
| --- | --- |
| `owner/repo`, `owner/repo@ref`, `github:owner/repo[@ref]` | `https://github.com/owner/repo.git` |
| `https://github.com/owner/repo` | the same (a GitHub page URL becomes its git URL) |
| `https://host/path.git`, `git+https://host/path.git#ref` | that repository, at `ref` |
| `ssh://git@host/path.git`, `git@host:path.git` | that repository over SSH |
| `#<40 hex digits>` or `@<40 hex digits>` | pins a commit instead of a branch or tag |
| `file:///abs/path`, `/abs/path`, `~/path`, `./path` | a local repository or folder |

`http://` is refused. The app reads `spellbar-marketplace.json` at the resolved commit, then
each plugin's `spellbar.json` and assets, and records the marketplace in `plugins.lock`.
Entries that cannot be read (missing manifest, ID mismatch, an unreachable pinned repository)
are left out and listed under the marketplace's problems; the rest still show.

**The built-in git client.** Repositories are read with gitoxide, so no git installation or
account is needed. Remote repositories are cloned **bare and shallow** (depth 1) into the cache
folder, one clone per repository, ref and commit; refreshing fetches again and replaces the
clone. Local repositories (a path or `file://`) are opened in place. Files are read from the
commit's tree, never from a working copy. Private repositories work through the user's git
credential helpers or SSH agent.

**Refreshing.** Added marketplaces are fetched again once a day while the app runs, or with
Refresh. A newer version listed for an installed plugin shows as an update. With **automatic
updates** on for a marketplace (off by default), updates that ask for **nothing new** install on
their own; an update that asks for more always waits for the user.

**Removing** a marketplace offers to uninstall its plugins (deleting what they stored) or to
keep them as direct installs from the same source.

Not built yet: a policy file for managed setups that restricts which marketplaces may be added,
and the `spellbar marketplace` and `spellbar plugin` commands of the app's own command line.

### 7.2 Plugin packages and the catalogue

Whatever the source, the app installs a **built package**: `spellbar.json`, `dist/` (one
`dist/<command>.js` per command, written by `spellbar-plugin build`), `assets/`, `metadata/`
(store screenshots), `README.md`, `CHANGELOG.md` and a licence file. Nothing else is copied, so
sources, tests and dotfiles never reach the plugins folder. **The app never builds**: it runs
no build step, package manager or git binary.

| Source | What is installed |
| --- | --- |
| Path in a marketplace or git repository | The committed `dist/` beside the plugin's `spellbar.json`, at the pinned commit. Authors commit `dist/` (`spellbar-plugin build` keeps it reproducible); a plugin without it is refused with a hint. |
| `.spellbar` package (bundle URL or file) | The package, checked against its `sha256` before it is unpacked |
| Official marketplace | The package its CI built from source, checked against the catalogue's `sha256` and the build attestation |
| Local folder | A copy of the folder's package files. Folders being developed stay under `[plugins] dev-folders` or `spellbar-plugin dev`. |

Building from source is for development only (`spellbar-plugin dev`, `build`, `pack`); a
marketplace that wants to ship builds made by CI publishes packages and a catalogue
(`spellbar-plugin marketplace build`).

**Development folders.** `spellbar-plugin dev` loads a folder for as long as it runs; to keep
plugins in development loaded without it, `settings.toml` lists them under
`[plugins] dev-folders`: a folder with `spellbar.json`, or a folder whose subfolders hold
plugins. They load before installed plugins and win over an installed copy with the same ID.
Nothing is approved when they load: they ask on first use like any plugin. A folder that cannot
load appears in root search with its problems.
[`examples/plugins/hello`](../../examples/plugins/hello) and
[`examples/plugins/issues`](../../examples/plugins/issues) are such plugins; the
[getting-started guide](../guide/plugins/getting-started.md) builds one.

**Package files.** A `.spellbar` file (written by `spellbar-plugin pack` and `marketplace
build`) is a zip of the files above: entries sorted by name, deflated, dated 1980-01-01 00:00,
so the same build gives the same bytes and the same SHA-256. The app refuses absolute paths,
`..`, links, duplicate entries, more than 4096 files, a file over 16 MB, a package over 64 MB
and more than 128 MB unpacked. A local folder is hashed as a tree (`tree-sha256`: SHA-256 over
the sorted paths and file hashes), recorded in `plugins.lock`.

**The catalogue** (`index.json`, JSON Schema:
[`schemas/catalogue.v1.json`](../../schemas/catalogue.v1.json)) is what a marketplace
publishes once its packages are built, and what the store shows. The official marketplace
serves it from GitHub Pages; for git and folder marketplaces the app writes the same format into
its cache from `spellbar-marketplace.json`, so the store has one shape to show.

```jsonc
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/catalogue.v1.json",
  "format": 1,
  "marketplace": { "name": "spellbar", "title": "Spellbar", "owner": { "name": "Spellbar" },
                   "repository": "https://github.com/DavidNiessen/spellbar", "commit": "3f9c2e1a…" },
  "generated": "2026-12-12T10:00:00Z",           // RFC 3339; never older than the cached one
  "plugins": [{
    "id": "spellbar.hello", "name": "Hello", "version": "1.0.0", "description": "…",
    "author": "Spellbar", "license": "MIT", "categories": ["fun"], "platforms": [],
    "engine": "^1.0.0", "capabilities": { "clipboard": ["write"] },
    "commands": [{ "name": "say-hello", "title": "Say Hello", "mode": "view" }],
    "widgets": [],
    "icon": "assets/spellbar.hello/icon.png",    // locations are relative to index.json,
    "readme": "assets/spellbar.hello/README.md", // or https:// URLs
    "screenshots": ["assets/spellbar.hello/screenshot-1.png"],
    "source": { "type": "path", "path": "extensions/spellbar.hello", "commit": "3f9c2e1a…" },
    "package": { "url": "packages/spellbar.hello-1.0.0.spellbar", "sha256": "…", "size": 4096,
                 "attestation": "packages/spellbar.hello-1.0.0.spellbar.minisig" },
    "featured": false, "updated": "2026-12-12"
  }],
  "revoked": [{ "id": "acme.wiki", "versions": "<2.0.1", "reason": "…" }]
}
```

`source.type` is `path` (in the marketplace's repository), `git` (`url`, `ref`, `commit`,
`path`) or `bundle` (`url`). An entry without `package` is installed from its source. Versions
are SemVer; `engine` is the plugin API range of the manifest.

### 7.3 Installed state: `plugins.lock`

Installed plugins, added marketplaces and the user's approvals are recorded in `plugins.lock`
(TOML, JSON Schema of its contents:
[`schemas/plugins-lock.v1.json`](../../schemas/plugins-lock.v1.json)) in the config folder.
The file is plain text so it syncs with the rest of the configuration (SET-4): another machine
with the same file has the same plugins pinned to the same commits and checksums, and is asked
only for capabilities never approved there.

```toml
# Written by Spellbar: the installed plugins, added marketplaces and what you allowed.
version = 1

[marketplaces.acme-tools]
url = "https://github.com/acme/spellbar-plugins.git"
ref = "main"
commit = "3f9c2e1a…"
fetched-at = 1765530000000          # milliseconds since 1970
auto-update = false

[plugins."acme.issues".install]
version = "1.2.0"
installed-at = 1765530000000
marketplace = "acme-tools"          # absent for direct installs
source = { type = "git", url = "https://github.com/acme/spellbar-plugins.git", ref = "main", path = "plugins/issues" }
resolved = { commit = "3f9c2e1a…", tree-sha256 = "…" }
auto-update = false

[themes."acme.night".install]       # installed themes (section 7.8), recorded like plugins
version = "1.0.0"
installed-at = 1765530000000
marketplace = "acme-tools"
source = { type = "git", url = "https://github.com/acme/spellbar-plugins.git", ref = "main", path = "themes/night" }
resolved = { commit = "3f9c2e1a…", sha256 = "…" }

[plugins."acme.issues".grant]
capabilities = { network = ["api.example.com"], clipboard = ["write"] }
source = "user"
approved-at = 1765530000000
```

- `install.source.type` is `git` (`url`, `ref`, `path`), `bundle` (`url`, the package's URL or
  file) or `path` (a local folder). `resolved` holds the `commit`, the package's `sha256` and
  the unpacked files' `tree-sha256`, whichever apply.
- `grant` is what the user allowed (section 3); a plugin loaded from a development folder has a
  `grant` and no `install`. Keys are kebab-case; unknown keys and versions are refused.
- A file that cannot be read is moved aside to `plugins.lock.damaged` and the app starts with
  an empty one, so a bad sync never blocks the app.
- Before this file existed, approvals lived in `plugin-grants.json` in the data folder. The
  first time `plugins.lock` is opened beside such a file, its approvals are carried over (a
  plugin already in the lock keeps its own) and the old file is renamed
  `plugin-grants.json.migrated`, so it is read exactly once.

Not built yet: installing on a second machine what its synced `plugins.lock` lists but its
plugins folder lacks (the plugin shows as missing until it is installed again).

### 7.4 The official marketplace

The official marketplace is this repository: `spellbar-marketplace.json` at its root lists the
plugins kept in `extensions/<id>/`, the themes kept in `themes/<id>/` and plugins pinned in
other repositories. It is always there, cannot be removed, and its listings read "Reviewed by
Spellbar". Its CI publishes the catalogue at
`https://davidniessen.github.io/spellbar/extensions/index.json`, built with `spellbar-plugin
marketplace build` as part of the website (`.github/workflows/pages.yml`, on every push to
`master`), with its packages and store assets beside it; contribution rules, review and CI are in
[`extensions/CONTRIBUTING.md`](../../extensions/CONTRIBUTING.md).

**Signatures.** CI signs with a minisign key (Ed25519 over the BLAKE2b-512 hash of the file,
the format of `minisign -S`); the app carries the public keys and checks:

- `index.json.minisig` signs the catalogue. Its trusted comment is
  `{"catalogue":1,"name":"spellbar","generated":"<the catalogue's generated>"}`, so a signature
  cannot be moved to another catalogue, and a refresh that is older than the cached catalogue
  is refused (no rollback).
- `<id>-<version>.spellbar.minisig` is the package's **build attestation**: it signs the
  package's bytes, and its trusted comment says what was built from where:
  `{"attestation":1,"id":"…","version":"…","sha256":"…","repository":"…","commit":"…","path":"…","builder":"<CI run URL>"}`.
  Every field must match the catalogue entry and the downloaded package.

Packages of the official marketplace install only with a valid attestation; a SHA-256 that
does not match, a signature by another key, or a missing attestation stops the install with
the reason. Until the first key is published, the app carries none and the store says the
official marketplace has not published a signed catalogue yet; added marketplaces and direct
installs work regardless.

**Key management.** The secret key lives only in the repository's CI secret store
(`SPELLBAR_MARKETPLACE_KEY`, the contents of the key file `spellbar-plugin marketplace keygen`
writes; minisign's password-protected keys are not supported by the CLI). Public keys are
listed in `extensions/KEYS.md` and compiled into the app (`OFFICIAL_KEYS` in
`crates/spellbar-market/src/signature.rs`). To rotate, a release ships the new public key next
to the old one, CI switches to the new key, and a later release drops the old one. A
compromised key is removed in a release of the app; catalogues signed by it stop verifying.
Debug builds accept `SPELLBAR_OFFICIAL_INDEX` (a URL or path) and `SPELLBAR_OFFICIAL_KEY` (a
public key) to try the official store against a local catalogue.

**Official catalogue rules.** The official `spellbar-marketplace.json` is a marketplace file
of section 7.1, checked by `spellbar-plugin marketplace check` like any other (the same schema
and rules as the app), with these rules on top, which `pnpm marketplace:check` adds:

- `name` is `spellbar` and there is a `description`;
- an in-repo plugin's source is exactly `"extensions/<id>"` and a theme's `"themes/<id>"`, so
  folder names equal the IDs; every folder in `extensions/` is listed;
- an external entry is a `github` or `git` source (HTTPS, no credentials, no `path`: its
  `spellbar.json` is at the repository's root) with both `ref` and a full lowercase `commit`;
  `bundle` sources are refused, because CI builds everything from source;
- entries are sorted by `id`, and IDs are unique across plugins and themes;
- `maintainers` (section 7.1) become the code owners of an in-repo plugin or theme next to the
  repository's maintainers, through a generated block of `.github/CODEOWNERS`
  (`pnpm marketplace:check --write-codeowners`); the check fails when the two disagree.

An in-repo plugin folder holds its source, `spellbar.json`, `package.json`, `README.md` (with a
`## Permissions` section that names every capability), `CHANGELOG.md` (with a section for the
current version), `LICENSE` or a `license` in `package.json`, tests, the icon, one to six
landscape PNG screenshots at least 800 px wide in `metadata/`, and the committed `dist/`
(section 7.2), which must be byte-identical to a fresh build.

Both ways get the same review. CI (`.github/workflows/marketplace.yml`) runs
`pnpm marketplace:check`, which works the same on a laptop, for every changed plugin (all of
them when the catalogue tooling changes); an external entry is fetched at its pinned commit,
which must match `ref`, and checked like an in-repo one:

- `spellbar-plugin marketplace check` (schema, IDs, manifests), the official rules above and
  the folder layout;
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

An in-repo theme folder holds `theme.json` (which `spellbar-plugin theme check` accepts with no
errors: the schema, the bounds and contrast of section 7.8), `README.md`, `CHANGELOG.md` (with a
section for the current version), one to six landscape PNG screenshots at least 800 px wide in
`metadata/` and, unless the `license` in `theme.json` says so, a `LICENSE`. The editor's
**Prepare for Submission** writes exactly this folder. Themes run nothing, so they need no
build, lint or capability diff.

A separate workflow (`marketplace-comment.yml`) posts the report as one pull request comment and
sets the labels, so code from a pull request never runs with write access.

A maintainer reviews. `CODEOWNERS` lets authors approve updates to their in-repo plugin;
new plugins, external commit bumps and widened capabilities always need a maintainer.

On merge, CI builds every changed plugin from source (never trusting a committed `dist/`),
records the SHA-256, creates a signed build attestation, publishes the `.spellbar` package beside
the catalogue and regenerates `index.json` on GitHub Pages. The app reads the official
catalogue from that index (fast, no clone needed) and verifies hash and attestation before
installing. The website's marketplace pages (`/marketplace/`, a page per plugin and theme with
its README, screenshots, permissions, versions and a `spellbar://store/<marketplace>/<id>`
Install link) are generated from the same index in the same build.

Policies (naming, quality bar, review times, removal, reporting a malicious plugin) are in
[`extensions/CONTRIBUTING.md`](../../extensions/CONTRIBUTING.md). The first plugins in the
official marketplace are maintained in this repository and double as examples of the API:
`spellbar.github`, `spellbar.feeds`, `spellbar.system-monitor`, `spellbar.convert` and
`spellbar.tips`.

### 7.5 Direct installs

Settings › Store › Manage › Install from Source takes the spellings of section 7.1:

- `owner/repo[@ref]`, `github:owner/repo[@ref]`, `git+https://host/path.git[#ref]`, an
  `ssh://` or `git@host:path` URL, optionally pinned to a commit (`#<sha>`);
- a folder with a built plugin;
- a `.spellbar` package file or `https://` URL.

The plugin's folder is read at the resolved commit; a direct install records its source in
`plugins.lock` and updates from the same source on request (Settings › Extensions › Update),
with the same capability rules.

### 7.6 Installing, updating, uninstalling

1. **Prepare.** The app downloads (or reads) the package, checks hash and signature, unpacks it
   into a hidden staging folder in the plugins folder, and checks its manifest: the ID it was
   listed under, the plugin API (`engine`) and the platform.
2. **Disclose.** The install dialog shows the name, version and author, the trust level,
   the source with the commit or SHA-256, and everything the plugin may do, with a warning
   for broad access (any host, broad file access, running programs). For an update, it shows
   the versions and only the capabilities that are **new or wider** than what the user allowed,
   and what the update no longer asks for.
3. **Commit.** Agreeing moves the staged folder into place (the previous version is kept aside
   until the move succeeded), records the install in `plugins.lock` and grants the declared
   capabilities; on an update, capabilities the user had turned off stay off. Cancelling
   deletes the staged files. The plugins load again at once.

**Uninstalling** (Settings › Extensions or the plugin's store page) removes the plugin's
folder and its `plugins.lock` entry with its approvals, and, when the box is left checked,
what it stored (`LocalStorage`, cache). Preferences in the credential store stay.

### 7.7 Security model across sources

- The sandbox and capability broker are the security boundary. Review and signatures add
  confidence; they are not what keeps a plugin contained.
- Nothing installs without the dialog of section 7.6, wherever the request came from (a link,
  the store, an automatic update that asks for more).
- Plugin IDs are unique across sources: an install from another source than the installed copy
  says so in the dialog ("Replaces the copy from …"), never replaces it silently.
- A marketplace can **revoke** versions (`revoked` in its manifest or catalogue): a revoked
  version installed from that marketplace no longer loads, shows the reason in root search and
  the store, and cannot be installed.
- Links to plugin commands (`spellbar://extensions/…`) ask before they run.

### 7.8 Themes (EXT-10)

A theme is one JSON file, `theme.json` (JSON Schema:
[`schemas/theme.v1.json`](../../schemas/theme.v1.json)), that maps the design tokens of
[design.md](design.md) section 2 for a light appearance, a dark one or both:

```json
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/theme.v1.json",
  "format": 1,
  "id": "acme.night",
  "name": "Night",
  "version": "1.0.0",
  "author": "Acme",
  "description": "Deep blue with a cyan accent.",
  "license": "MIT",
  "colors": {
    "dark": {
      "panel": "#0c1120",
      "text": "#e6edff",
      "textSecondary": "#a3b0cc",
      "accent": "#38bdf8"
    }
  },
  "radius": { "panel": 10, "control": 6 },
  "font": { "family": "Inter", "size": 13 },
  "vibrancy": 0.6,
  "density": "compact"
}
```

- **Colors** per appearance: `panel`, `text`, `textSecondary` and `accent` are required;
  `surface`, `surfaceRaised`, `border`, `separator`, `hover`, `selection`, `textTertiary`,
  `placeholder`, `accentContrast`, `success`, `warning` and `danger` are worked out from them
  when left out. Values are hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`) or `rgb()`/`rgba()`.
  A theme with one appearance shows it whatever the system's appearance.
- **Bounds**: `radius.panel` 0–24 px, `radius.control` 0–16 px, `font.size` 12–16 px,
  `font.family` up to 120 letters, digits, spaces, commas, quotes and hyphens (the system font
  always follows as the fallback), `vibrancy` 0–1 (how much of the desktop shows through where
  the platform blurs it), `density` `comfortable` or `compact` (row and field heights).
- **Contrast** (WCAG 2.2, measured as people see it: translucent colors over the panel, the
  panel over the desktop of its appearance). Text, secondary text and text on the accent must
  meet the minimum (4.5:1 for text on the panel, raised surfaces and the selection; 3:1 for
  secondary text and text on the accent) or the theme is refused; below the AA target (4.5:1)
  and for tertiary text, placeholders, the accent and the semantic colors below 3:1 the editor
  and `theme check` warn. A theme marked `"highContrast": true` is held to AAA: 7:1 for text,
  4.5:1 for the rest, 3:1 for borders, as errors.
- **IDs** are reverse-domain like plugins'. `spellbar.` is for the themes that ship with the
  app: Spellbar (the default), High Contrast, and Paper, Grove, Ember and Midnight, which are
  also entries of the official marketplace (`themes/<id>/`). The app, `spellbar-plugin theme
  check` and `pnpm marketplace:check` apply the same rules (one implementation in
  `@spellbar/ui`'s `theme` module, mirrored for the errors in `spellbar-market`'s `theme`
  module, with a test that the schema and both agree).

**Where themes come from.** A theme ID is looked up in the user's themes folder
(`themes/<id>.json` in the config folder, which syncs, written by the editor or by hand),
then in installed themes (`themes/<id>/theme.json` in the data folder), then among the
built-in ones; a file that cannot be used is listed with its problems in Settings ›
Appearance and the default theme shows instead. Both folders are watched: a theme saved in
the editor, edited by hand or installed applies at once.

**Applying.** The settings file's `[appearance] theme-id` picks the theme and `theme` the
appearance (system, light or dark). Every window (bar, HUD, settings, onboarding, widgets,
desktop widgets, the dock) writes the theme's tokens as custom properties on its root; the main
process injects the theme file into a new window so its first paint is already right. A switch
fades the colors over in 180 ms, instantly with reduced motion. The
default theme turns into High Contrast while the system asks for more contrast (SET-9), and
with the system's forced colors on, themes keep only their sizes and radii. Canvas widgets get
the theme through their bridge (`spellbar.theme`, `onThemeChange`, and `--spellbar-<token>`
custom properties on the frame's root; see the widget guide).

**From the bar.** Change Theme lists the built-in themes, then the usable files of the user's
and installed themes, with the one in use selected. As the selection moves, the app sends the
bar a `ThemePreview` event with the selected theme's ID, which the bar paints without saving
anything; leaving the list sends `null`, and ↵ sets `theme-id` (the preview ends when the
settings name the previewed theme). Toggle Light and Dark sets `theme` to the other of light
and dark; from `system`, to the opposite of what the system shows.

**In the store.** Marketplaces list themes like plugins (section 7.1). When a marketplace is
read, each theme's file is checked and copied into its catalogue with its SHA-256, README and
screenshots; the official catalogue lists the same, signed with the catalogue. Themes run
nothing and ask for nothing, so installing has no permission step: the file is checked against
the catalogue's SHA-256 and the theme rules, written to the themes folder and recorded under
`[themes]` in `plugins.lock` (section 7.3). The store shows themes as cards with a live preview
from the file, offers Install, Update (a newer listed version), Use Theme and Uninstall
(uninstalling the theme in use goes back to the default), and needs no install for themes
that ship with the app unless the marketplace lists a newer version. Removing a marketplace
uninstalls its themes or keeps them, like its plugins.

**The editor** (Settings › Appearance): a gallery of every theme (Use, Duplicate, Export, and
Edit and Delete for the user's own), New Theme (a copy of the one in use), Import, and Get More
Themes (the store's themes). The editor shows a live preview of the bar's real components
(search field, results with a selection, tags and hotkeys, the footer with a toast) and a form
with a failure toast, over a desktop, in either appearance; every color with a swatch (the
system's picker), its value, **pick from the screen** (the color picker of COLOR-1) and "work it
out again", with contrast indicators for each pair it is checked in; appearances, corners, text
size and font, translucency, density and the high-contrast mark; problems as they happen.
**Save** writes the user's themes folder, **Save and Use** also picks it, **Export** saves the
file anywhere. **Prepare for Submission** writes `themes/<id>/` into a clone of a marketplace
repository with `theme.json`, a README and a changelog (both editable first) and screenshots
of each appearance drawn from the preview's layout and tokens (1280 × 720 PNG), and gives the
entry to add to `spellbar-marketplace.json`.

## 8. Protocol adapters (EXT-9)

Existing scripts work without a plugin. Every adapter is a script command: an executable in a
script folder with an `@spellbar.` comment header (see the
[script commands guide](../guide/script-commands.md)); `@spellbar.mode` says which protocol it
speaks. The views they produce are ordinary list and detail views of the view protocol, so
they look and behave like built-in ones (filtering, actions, ⌘K, shortcuts).

| Adapter | `@spellbar.mode` | Contract |
| --- | --- | --- |
| Script command | `full`, `compact`, `silent`, `inline` | Runs once per use; output in a view, the HUD, nowhere, or the root search subtitle. |
| JSON list script | `list` | Prints a JSON item list (§8.1); Spellbar shows and filters it. `@spellbar.filter script` runs it again for every query instead. |
| dmenu script | `dmenu` | Prints one choice per line; the chosen line goes back to a second run (§8.2). |
| JSON-RPC | `jsonrpc` | A process that stays up while its list is shown and answers JSON-RPC 2.0 over stdio (§8.3). |
| dmenu from outside | (none) | `spellbar choose` (alias `spellbar dmenu`) reads choices from stdin and prints the selection, for scripts that run outside Spellbar; see [architecture](architecture.md#31-deep-links-and-the-command-line). |

Adapter scripts take arguments like any script command (`@spellbar.argument1..3`), passed as
their first arguments. Every run gets `SPELLBAR_ADAPTER` (`list`, `dmenu` or `jsonrpc`) in its
environment. They run outside the plugin sandbox, with the user's rights, exactly like other
script commands; they are local only and not accepted in the marketplace. Examples are in
`examples/scripts/`.

### 8.1 JSON item lists

What `list` scripts print and JSON-RPC scripts answer `query` with:

```json
{
  "placeholder": "Search issues",
  "empty": "No issues",
  "items": [
    {
      "id": "42",
      "title": "Fix the build",
      "subtitle": "#42 · open",
      "arg": "42",
      "url": "https://example.com/issues/42",
      "path": "~/code/app",
      "icon": "🐛",
      "keywords": ["ci"],
      "accessory": "today",
      "detail": "## Fix the build\n\nMarkdown beside the list",
      "actions": [
        { "title": "Close Issue", "type": "run", "value": "close 42", "shortcut": "mod+d" }
      ]
    }
  ]
}
```

A bare array of items is accepted, and a string stands for an item with that title. Only
`title` is required; `uid` is read as `id`; at most 10,000 items are kept. `icon` is an emoji,
`glyph:<name>`, or an image file (relative to the script). Action `type`s are `copy`, `paste`,
`open` (a web or mail link, else a file or folder), `reveal` and `run`; `value` defaults to the
item's `arg`, else its `url`, `path` or title. Without `actions`, a row opens its `url` or
`path` (and offers Reveal for a path), then offers Copy and Paste (⌘⇧↵) of its value.

`run` hands the row back to the script: it runs again with `SPELLBAR_ACTION=run`,
`SPELLBAR_ARG=<value>` and the value as its last argument. What it prints then decides what
happens: nothing closes the bar, another item list opens as the next view, anything else is
shown in the HUD (last line). A non-zero exit shows a failure toast with its error output.

With `@spellbar.filter script` (also `rerun`), Spellbar runs the script for every query
(as `SPELLBAR_QUERY` and as the last argument, after the declared arguments) and shows its
items unfiltered. Runs for an outdated query are stopped. Without it (or with `spellbar`,
also `client`), the script runs once when the view opens and Spellbar ranks the items as the
user types. The header warns when `filter` is set on a script that is not a `list` script.

### 8.2 dmenu scripts

The first run prints one choice per line (blank lines skipped); Spellbar shows them as a list.
The chosen line is passed to a second run as `SPELLBAR_CHOICE`, as the last argument and on
standard input. That run's output: nothing closes the bar, one line is shown in the HUD,
several lines are the next choices (and their choice runs the script again).

### 8.3 JSON-RPC over stdio

Spellbar starts the process when the command opens and stops it when the view closes: it
sends the `shutdown` notification, closes stdin, stops the process after one second and kills
it after two more. Messages are JSON-RPC 2.0, one JSON object per line in each direction;
lines that are not JSON are ignored, and standard error is kept (the last 20 lines) to explain
failures.

| Method (Spellbar → script) | Params | Result |
| --- | --- | --- |
| `initialize` | `{ "protocolVersion": 1, "adapter": "jsonrpc", "arguments": [...] }` | optional `{ "title", "placeholder" }`; an error `-32601` is accepted |
| `query` | `{ "query": "text", "arguments": [...] }` | a JSON item list (§8.1), shown unfiltered; asked again as the user types, 15 s timeout |
| `action` | `{ "item": { "id", "title", "arg" }, "action": "<title>", "value": "…", "query": "text" }` | an action result, below; 30 s timeout |
| `shutdown` (notification) | none | none; the process should exit |

Action results, by `type`: `close`; `hud` (`message`); `toast` (`message`, `style`:
`success` or `failure`); `copy` and `paste` (`text`); `open` (`target`); `refresh` (query
again); `query` (`query`: the new search text, which is then asked for); `items` (an item list, opened as the next view, which keeps talking to the same
process; optional `title`); `detail` (`markdown`, optional `title`); anything else keeps the
view as it is. The script may send the notifications `refresh` (query again now) and `log`
(`{ "message" }`, into Spellbar's log). Requests from the script are answered with
`-32601`. If the process exits or cannot be started, the view shows why with the end of its
error output.
