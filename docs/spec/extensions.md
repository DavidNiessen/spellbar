# Plugins, widgets and the marketplace

Status: draft · Last updated: 2026-12-11

## 1. Goals

- Writing a plugin should feel like writing a small React app: TypeScript, hooks, hot reload.
- Plugins look and behave like built-in commands, on every OS, in every theme.
- A plugin can only do what its manifest declares and the user approved.
- A bad plugin can't freeze, crash or slow down the bar.
- Publishing is a pull request to this repository; installing needs no server.

## 2. Anatomy of a plugin

```
my-plugin/
  glinto.json          manifest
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

### 2.1 Manifest (`glinto.json`)

```jsonc
{
  "$schema": "https://davidniessen.github.io/project-spotlight/schemas/plugin-manifest.v1.json",
  "id": "acme.issues",                 // reverse-DNS style, unique in the marketplace
  "name": "Issues",
  "version": "1.2.0",
  "description": "Search and create issues.",
  "author": "acme",
  "license": "MIT",
  "icon": "assets/icon.png",
  "categories": ["developer-tools", "productivity"],
  "platforms": ["macos", "windows", "linux"],
  "engine": "^1.0.0",                  // compatible Glinto API range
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

The JSON schema is published with the SDK and used by the CLI, CI and the app.

### 2.2 Command modes

| Mode | Behaviour |
| --- | --- |
| `view` | Pushes a view (List, Grid, Detail, Form) onto the bar. |
| `no-view` | Runs, optionally shows a toast or HUD, and closes. |
| `background` | Runs on an interval (minimum 1 minute) or on demand; no UI. Can update its root search subtitle. |
| `tray` | Renders a menu in the macOS menu bar, the Windows notification area or the Linux status notifier. |

### 2.3 Preferences

Types: `text`, `password`, `checkbox`, `dropdown`, `number`, `file`, `directory`, `app`.
Plugin-level and command-level. Missing required values open an onboarding form before the
command runs. `password` values are stored in the OS keychain.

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
| `ai` | `true` | Call the local model. |
| `ai.tools` | `true` | Offer tools to the model (each still checked against the plugin's other capabilities). |
| `oauth` | `["github.com"]` | Run an OAuth PKCE flow with that provider via a loopback redirect. |

Rules:

- Toasts, HUDs, navigation, the plugin's own storage and cache need no capability.
- An update that adds or widens a capability is installed but disabled until the user
  approves the change. Narrowing never asks.
- Users can revoke any capability; the plugin then gets a typed `PermissionDenied` error.
- `shell` and broad `fs` grants are shown with a warning and need maintainer sign-off in the
  marketplace.

## 4. SDK (`@glinto/api`)

### 4.1 Components

| Component | Purpose |
| --- | --- |
| `List`, `List.Section`, `List.Item`, `List.EmptyView`, `List.Dropdown` | Searchable list with sections, accessories (text, tag, date, icon), optional detail pane, filtering on or off, pagination. |
| `List.Item.Detail`, `Detail.Metadata.*` | Markdown detail with a metadata side panel. |
| `Grid`, `Grid.Section`, `Grid.Item` | Image or color tiles, configurable columns, aspect ratio and fit. |
| `Detail` | Full Markdown view (code, tables, images, math) with metadata. |
| `Form` and fields (`TextField`, `PasswordField`, `TextArea`, `Checkbox`, `Dropdown`, `DatePicker`, `TagPicker`, `FilePicker`, `Separator`, `Description`) | Forms with validation, drafts and stored values. |
| `ActionPanel`, `ActionPanel.Section`, `ActionPanel.Submenu` | Actions for the selected item; first runs on ↵, second on ⌘↵. |
| `Action` and presets (`Copy`, `Paste`, `Open`, `OpenWith`, `OpenUrl`, `Reveal`, `Trash`, `Push`, `SubmitForm`, `CreateSnippet`, `CreateQuicklink`) | Common actions with standard shortcuts. |
| `Tray`, `Tray.Item`, `Tray.Section`, `Tray.Submenu` | Tray menu commands. |
| `Widget.*` templates | See section 5. |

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
- **Hooks** (`@glinto/api/hooks`): `usePromise`, `useCachedPromise`, `useFetch`, `useForm`,
  `useStorage`, `useCachedState`, `useFrecencySorting`, `useExec`.
- **OAuth**: `oauth.pkce({ provider, clientId, scopes })` with token storage and refresh.

### 4.3 Runtime constraints

- ES2023 JavaScript in QuickJS; no Node built-ins. Pure-JS npm packages are bundled; packages
  that need Node APIs must use the SDK equivalents.
- Default limits per plugin: 64 MB heap, 200 ms of continuous CPU before an interrupt,
  10 seconds for a `no-view` command (all overridable by the user, not by the plugin).
- Plugins are unloaded when their views close and no background work is scheduled.

## 5. Widgets

Widgets show live information without opening a command.

| Surface | Where | Notes |
| --- | --- | --- |
| Bar row | Above results when the query is empty | Up to 4 widgets on a 12-column row; ↑ from the first result enters the row. |
| Desktop | Free-floating, pinned below normal windows | Per-display, remembered positions, snap to a grid. |
| Dock | A slim bar on a screen edge | Holds small widgets and command buttons; auto-hide. |

**Templates** (rendered natively, themed, accessible): `Stat`, `Stats`, `Gauge`, `Chart`
(line, bar, sparkline), `List`, `Status`, `Timer`, `Media`, `Image`, `Empty`.
Sizes: small (3 columns), medium (6), large (12). Each widget and item can have an action panel.

**Canvas widgets** render custom HTML/CSS/JS in a sandboxed iframe on an isolated origin with
a strict CSP and no network unless the plugin has the `network` capability. They exist for
visuals templates can't express (custom charts, art, games) and are reviewed more strictly.

Widgets refresh on their declared interval (minimum 1 minute, 10 seconds while visible
in the bar) and can be refreshed manually.

## 6. Developer experience (`@glinto/cli`)

| Command | Does |
| --- | --- |
| `npm create glinto-plugin` | Scaffold from templates (list, detail, form, background, tray, widget, AI tool). |
| `glinto dev` | Build, install into the running app in development mode, hot reload on save, stream logs. |
| `glinto build` | Production bundle; the same build CI runs. |
| `glinto lint` | Biome rules, manifest validation, capability lint (flags APIs used without a capability and capabilities never used). |
| `glinto test` | Headless test runner with a mock host and snapshot rendering of views. |
| `glinto submit` | Checks everything, then opens a pull request to the marketplace. |

## 7. Marketplace

The marketplace is the `extensions/` and `themes/` folders of this repository.

### 7.1 Submitting

1. Fork, add `extensions/<id>/` (or run `glinto submit`), open a pull request.
2. CI runs:
   - manifest schema validation and ID uniqueness;
   - licence check (OSI-approved licences only) for the plugin and its dependencies;
   - lint, type check, `glinto test`;
   - reproducible build with a pinned toolchain;
   - capability diff against the previous version, labelled for review;
   - static checks: no minified or obfuscated source, no `eval`, no secrets, bundle size limit;
   - asset checks: icon size, screenshots, README.
3. A maintainer reviews. `CODEOWNERS` lets authors approve updates to their own plugin;
   new plugins and widened capabilities always need a maintainer.
4. On merge, CI builds the bundle, records its SHA-256, creates a signed build attestation,
   uploads it to the marketplace release, and regenerates the catalogue index.

### 7.2 Distribution

- `index.json` (catalogue: id, versions, capabilities, hashes, attestation references,
  download URLs) is published to GitHub Pages together with the marketplace web page.
- Bundles are GitHub release assets.
- The app fetches the index, shows capabilities before install, downloads the bundle,
  verifies hash and attestation, then installs. Updates follow the same path.
- Plugins can also be installed from a local folder (development) or a bundle file
  (shown as unverified).

### 7.3 Policies

Published in `extensions/CONTRIBUTING.md`: naming, quality bar, review time goals, removal
policy, and security reporting for plugins.

## 8. Protocol adapters (EXT-9)

For users with existing scripts, Glinto accepts four plain protocols without writing a plugin:

| Adapter | Contract |
| --- | --- |
| Script commands | Executable file with a comment header (`title`, `mode`, `icon`, `argument1..3`). |
| JSON list script | Executable prints `{ "items": [...] }` with title, subtitle, arg, icon. |
| JSON-RPC | Long-running process speaking JSON-RPC 2.0 over stdio (`query`, `action`). |
| dmenu | `glinto dmenu` reads choices from stdin and prints the selection. |

Script-based adapters run outside the sandbox and are labelled as such; they are local only and
not accepted in the marketplace.
