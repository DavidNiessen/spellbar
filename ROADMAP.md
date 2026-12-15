# Roadmap

Spellbar is built in milestones. Each milestone is a series of small pull requests that each
leave `master` working. Feature IDs refer to [the product spec](docs/spec/product.md).

Status legend: ✅ done · 🚧 in progress · ⏳ planned

## M0 · Foundations ✅

- ✅ Product, architecture, plugin, AI and design specifications
- ✅ Monorepo scaffolding: pnpm and Cargo workspaces, Tauri app shell, shared tsconfig, Biome, rustfmt, clippy
- ✅ CI on every pull request: lint, type check, tests, build on macOS, Windows and Linux
- ✅ Conventional commit checks on pull request titles
- ✅ Design tokens and base components in `@spellbar/ui`

## M1 · The bar ✅

- ✅ Window: pre-warmed translucent panel, show/hide animation, multi-display placement (BAR-13)
- ✅ Global hotkey on every platform: macOS, Windows, X11, Wayland through the XDG GlobalShortcuts portal (bar and item hotkeys in one session; desktops without the portal fall back to `spellbar toggle`, which Settings and onboarding explain) and `spellbar toggle` (BAR-1, SET-7). The portal path is tested against a portal on a private bus, not yet on a real KDE or GNOME desktop
- ✅ Search core in Rust: providers, fuzzy matching, ranking with explanations, frecency (BAR-2, BAR-3)
- ✅ Applications provider and actions: APP-1 open, reveal, copy path, quit and force quit (asks first); APP-2 alias and hotkey with open or toggle, run as administrator (Windows `runas`, Linux `pkexec`; macOS has no supported way and does not offer it), launch arguments, environment, working folder and named presets in `commands.toml`, edited in Settings › Commands and used by Open, the alias and the hotkey
- ✅ List UI: sections, selection animation, footer, action panel (BAR-9)
- ✅ Navigation stack and keyboard map: Esc pops, ⌘Esc / Shift+Esc pops to root, pop to root after a delay set in `settings.toml` (BAR-10)
- ✅ Favorites, aliases, command hotkeys with a recorder and conflict detection, kept in `commands.toml` (BAR-5, BAR-8; on Wayland item hotkeys go through the desktop portal like the bar's)
- ✅ Settings window, first version (SET-1), TOML configuration with hot reload (SET-3): the settings window with search, General, Commands, Fallback Commands, Clipboard, Files, Window Management, Snippets, Quicklinks, Scripts, Advanced and About pages, `settings.toml` for every general setting with per-system overrides (`[os.<macos|windows|linux>.<table>]`; together with the per-computer `[machine.<name>.<table>]` of SET-4 one model: computer over system over shared, edits go where the value comes from, rows marked "<system> only" or "This computer only" with Use Shared Value), snippets, quicklinks, scripts, `commands.toml` with the hotkey mode (open or toggle) chosen in the Commands table, the extensions tree with each plugin command's search settings (shown, alias, hotkey) next to its preferences, the update check in Settings › About (since M8). Per-OS sections cover `settings.toml`; the other files have none yet
- ✅ Onboarding: hotkey with a live check, permissions with live status and deep links, file search folders, clipboard history, the on-device model choice (starts the download since M6), tips; shown once per computer and from Run Setup Again or `spellbar://onboarding` (SET-2)
- ✅ Performance harness and budgets in CI: `pnpm perf` (`crates/spellbar-perf`) measures root search latency over 10k and 100k synthetic items, the engine's start and memory, and the release app's cold start, bar show time and idle memory, against `budgets.toml` and the last run on `master` (10 % plus slack); the `perf` workflow runs it under Xvfb on every pull request. Measured on Linux only. Idle memory is about 330 MB without plugins, over the 150 MB target: its budget guards against growth until the M9 memory audit

## M2 · Built-in commands 🚧

- ✅ Calculator engine with units, dates and time zones (CALC-1, CALC-2, BAR-4)
- ✅ Views for built-in commands: List, Grid, Detail and Form pushed onto the bar, using the same view protocol plugins will use (BAR-10)
- ✅ Clipboard history with privacy rules and encryption (CLIP-1, CLIP-2)
- ✅ Paste clips sequentially, with the keyboard hook text expansion uses (CLIP-1)
- ✅ Clipboard exclusions and retention in settings, with the settings window (CLIP-2, SET-1)
- ✅ Snippets, text expansion and dynamic placeholders (SNIP-1, SNIP-2)
- ✅ Quicklinks: URLs, app links and paths with arguments, open with a chosen app, presets for search engines and sites (LINK-1)
- ✅ File index and file search: root search, Search Files with a kind filter, preview, copy, reveal, move to trash (FILE-1, FILE-2)
- ✅ Open with and save as quicklink for files (FILE-2)
- ✅ Window management and window switcher (WIN-1, WIN-2)
- ✅ Emoji and symbols picker with skin tones, hiding emoji the system font cannot draw (EMOJI-1)
- ✅ System commands with confirmations (SYS-1)
- ✅ OS settings search (SYS-2)
- ✅ Recent files (FILE-8)
- ✅ Script commands: header with arguments and four output modes, script folders followed live, create from templates (SCRIPT-1)
- ✅ Fallback commands, web search and command arguments with remembered values (BAR-6, BAR-7)
- ✅ Fallback order in settings (BAR-7); Search the Web and Search Files (with the query) are the default fallbacks
- ✅ Deep links (SET-6)
- ✅ Command line: `spellbar toggle`, `run`, `search` and `choose` for choices from stdin, through a per-user control socket (SET-7)

## M2.5 · More built-in commands ✅

- ✅ Text tools and generators (TEXT-1)
- ✅ Timers, stopwatches and Pomodoro (TIMER-1)
- ✅ Color picker, color history and conversions (COLOR-1)
- ✅ Dictionary and inline definitions: the system dictionary on macOS, an open dictionary downloaded on request elsewhere (DICT-1, BAR-4)
- ✅ Processes with CPU, memory and ports (APP-5), developer projects and SSH hosts (DEV-1)
- ✅ Browser bookmarks and history; open tabs on macOS (BROWSE-1)
- ✅ Contacts from the address book and vCard folders (CONTACT-1); My Schedule and "join next meeting" from system calendars and iCalendar folders (CAL-1)
- ✅ OS toggles: volume, Do Not Disturb, show desktop, hide apps, brightness, Bluetooth, Wi-Fi, empty clipboard, hidden files, each where the OS allows it
- ✅ Run the user's own OS automations with parameters: Shortcuts on macOS, script commands elsewhere, all on the Automations page (SYS-3)
- ✅ Run dialog with completion and history (RUN-1)
- ✅ Scoped search with keyword chips (BAR-17) and file search operators (FILE-7)
- ✅ File contents through the OS index: metadata index, Windows Search, LocalSearch (FILE-6)

## M3 · Plugin platform ✅

- ✅ Manifest schema and validation (`schemas/plugin-manifest.v1.json`)
- ✅ Plugin host sidecar with QuickJS, limits and crash recovery (EXT-2)
- ✅ Capability broker and audit log with first-use permission prompts in the bar (allow once, always, don't allow) and per-capability choices in Settings › Extensions (EXT-3)
- ✅ `@spellbar/api`: React reconciler, components, host APIs, hooks: List, Grid, Detail, Form with `DatePicker`/`TagPicker`/`FilePicker`, ActionPanel and action presets, navigation, toasts that update the bar after an action returned, clipboard, `fetch` and `WebSocket` through the broker, `OAuthClient` (PKCE with a loopback redirect, tokens in the keychain), `AI.ask`/`AI.stream`/`useAI` with the user's model for extensions, storage, cache, preferences, environment, `onSelectionChange`, pagination with infinite scroll, `usePromise`, `useFetch`, `useLocalStorage` (EXT-1). The sign-in has been tested against a provider played by the tests, not yet against a real one
- ✅ Command modes: view, no-view, background on an interval with jitter (subtitle in root search), tray menus with an icon per command (EXT-4)
- ✅ Preferences with stored values, passwords in the OS keychain, an onboarding form before the first run, and the plugin tree in Settings › Extensions (SET-1)
- ✅ Development plugins: `[plugins] dev-folders` with Reload Plugins, and `@spellbar/cli` (`spellbar-plugin` create from nine templates, dev with hot reload over the control socket and source-mapped logs, build, lint, test with `@spellbar/api/testing`, pack to `.spellbar`; the `ai-tool` template since M6) (EXT-6)
- ✅ Privacy dashboard in Settings › Privacy and root search: declared vs. granted capabilities with last use, the audit log with filters, paging and JSON export, storage, schedules and last runs, revoke, clear data, turn plugins off, and Spellbar's own data with clear actions (EXT-11)

## M4 · Widgets ✅

- ✅ Widget templates (Stat, Tiles, Gauge, Chart, List, Clock, Timers, Image, Text, Empty) in `@spellbar/api`, the bar's widget row above the empty state's results with keyboard navigation and a keyboard-first customize mode kept in `widgets.toml`, and built-in clock, world clock, calendar, timers, recent clipboard and system stats widgets (EXT-5, BAR-5)
- ✅ Desktop widgets (borderless, below other windows or normal, snapped to a grid, positions per display arrangement, click-through when locked; Wayland keeps them as normal windows) and the dock (any edge, auto-hide)
- ✅ Canvas widgets in sandboxed frames on the `widget-canvas:` scheme: strict CSP and headers, no network but the broker-checked bridge, frame-rate, responsiveness and memory guards; `widget` and `canvas-widget` templates in `@spellbar/cli` and a widgets example plugin

## M5 · Marketplaces ✅

- ✅ Marketplace manifest schema, package format and `plugins.lock` (`schemas/marketplace.v1.json`, `catalogue.v1.json`, `plugins-lock.v1.json`; approvals moved from `plugin-grants.json`)
- ✅ Git sources with a built-in git client: added marketplaces and direct installs (EXT-12, EXT-13)
- ✅ Official marketplace: `extensions/` and `themes/` structure, contribution guide, CODEOWNERS
- ✅ Submission CI: validation, reproducible builds (in-repo and pinned external), capability diff, static checks; broad grants (any host, broad file access, shell, clipboard history) need a maintainer sign-off with its reason in the catalogue entry's `signOffs`, shown on the plugin's page
- ✅ Publishing: packages, hashes, attestations, catalogue index (EXT-7): `spellbar-plugin marketplace`; the official public key is still to be generated and published
- ✅ In-app store: official and added marketplaces, install with permission disclosure, update, uninstall; `spellbar://store/…` and `spellbar://extensions/…` links
- ✅ First-party plugins that prove the API: GitHub, feeds, system monitor widgets (with the
  `system.stats` capability), unit converter, tips
- ✅ Themes and the theme editor (EXT-10): `theme.json` format with WCAG AA contrast checks (AAA for high-contrast themes), applied live to every window and to canvas widgets, built-in light/dark, high-contrast and four extra themes, themes in the store and the official marketplace, and the editor in Settings › Appearance with a live preview, pick from screen, import/export and "Prepare for Submission"; bar commands Change Theme (previews the selected theme in the bar) and Toggle Light and Dark

## M6 · On-device AI 🚧

- ✅ AI sidecar with llama.cpp: framed JSON protocol, streaming, cancellation, context fitting, supervised with backoff and idle unload; model manager in Settings › AI with resumable, checksum-verified downloads, disk and memory checks, delete, default model and limits; onboarding and `[ai] download-model` start the download (AI-1)
- 🚧 Model releases with manifest and checksums: manifest format, `scripts/publish-models.mjs` and the pinned manifest are done; the `models-2026.12` release is not uploaded yet, and its checksums come from the upstream files until it is
- ✅ Quick AI on Tab, and the chat window with search, rename, delete, regenerate, stop, copy, instructions per chat and clipboard or selection attachments (AI-2, AI-3; pins, branches and file attachments later)
- ✅ AI commands: built-in writing tools with a word diff, and the user's prompt templates in `ai-commands.toml`, edited in Settings › AI (AI-4)
- ✅ GPU builds for Windows and Linux (Vulkan) in release packaging: the release workflow builds the Windows x64 and Linux x64 AI sidecars with Vulkan (the Linux packages depend on the Vulkan loader); ARM64 builds stay on the CPU. Not yet run on real hardware: the first release must confirm the sidecar starts on a machine without a GPU driver
- ✅ Tool calling: grammar-constrained calls, the tool loop with a step limit, tool cards in chat with approval, Spellbar's own tools and plugin tools (`defineTool`, manifest `tools`, the `ai-tool` template) with capability checks, per-tool approval, audit log and privacy dashboard rows (AI-5)
- ✅ MCP: client for stdio and Streamable HTTP servers (event streams with notifications and server requests, sessions started again after a 404, the server's own GET stream, resuming with `Last-Event-ID`) in Settings › AI with their tools and approval policies, and Spellbar's own local server (off by default, 127.0.0.1 only, token file, per-client approval) (AI-6)
- ✅ Translation: Translate command, inline `translate … to …`, Translate Selection, language detection and JSON-constrained output, `[ai] translate-to`, and the two-pane Translator window (detected or picked source language, remembered target, swap, copy and paste, streaming, opened with the selection or from a bar translation) (AI-9)
- ✅ Optional external providers: OpenAI-compatible and Anthropic-compatible APIs with keys in the keychain, Ollama and LM Studio, chosen per feature (on-device by default), marked when they leave the computer, with audit entries and privacy dashboard rows; Settings › AI asks for a model only for features that answer on the device; `ai-providers.json` applies hand edits live (AI-7)
- ✅ Presets: instructions, model or provider, temperature and allowed tools, as “Ask …” commands in the bar and a choice per chat (Continue in Chat keeps the preset), shared through the clipboard; `ai-presets.json` applies hand edits live (AI-11)
- ✅ Evaluation suite: writing, translation and tool-calling suites built with the app's own prompts, `pnpm ai:eval` with pass rates for the sidecar or a provider, and an optional workflow

## M7 · Website ✅

- ✅ Landing page: animated bar, a live demo of the real bar on sample data, features, privacy, downloads per platform (GitHub releases), open source; light and dark (`website/`, Astro)
- ✅ Documentation: the user guide and plugin developer guide from `docs/guide/`, a page per built-in feature, and an API reference generated from the SDK with TypeDoc at build time; local search with Pagefind; the build fails on broken internal links
- ✅ Marketplace pages generated from the catalogue: an index with search and categories, a page per plugin and theme (README, screenshots, permissions, versions, Install with a `spellbar://store/…` link and fallback steps); the catalogue itself is served at `/extensions/index.json`
- ✅ GitHub Pages deployment: `.github/workflows/pages.yml` builds and deploys with `actions/deploy-pages`; the address comes from the Pages settings, so a custom domain needs no change

## M8 · Open source and release 🚧

- ✅ Product name Spellbar (was Glinto), kept in `brand.json` and changed with `pnpm rename-brand`; the first start carries over the old name's settings, data, credential store entries and login item, and `glinto://` links and `@glinto.` script keys keep working
- Remove the `glinto://` link alias one release after the first public one: set `linkAlias` to `false` in `brand.json` and run `pnpm rename-brand`; drop reading `@glinto.` script keys at the same time
- ✅ Licence (MIT), README, contributing guide, code of conduct (Contributor Covenant 2.1), security policy, support page, issue forms (bug, feature, plugin request), pull request template, Dependabot (grouped cargo, npm and Actions updates), `.gitattributes` for generated files, package metadata, CODEOWNERS for the release pipeline
- ✅ release-please for the app and packages: the app (tags `v*`, version kept in `tauri.conf.json`, `apps/desktop/package.json`, the Cargo workspace and `Cargo.lock`) and the SDK (`@spellbar/api` and `@spellbar/cli` with linked versions, tags `api-v*`/`cli-v*`), changelogs per component; npm publishing waits until `@spellbar/api` builds JavaScript and declarations and drops `private` (docs/releasing.md)
- ✅ Release builds: `release.yml` builds macOS (Apple silicon and Intel), Windows (x64, ARM64) and Linux (x64, ARM64: AppImage, deb, rpm) with both sidecars, signs and notarises when the secrets exist (Developer ID and notarisation, Azure Trusted Signing or a certificate; skipped with a warning otherwise), uploads update packages with signatures, `latest.json`, `SHA256SUMS` and build provenance attestations, then publishes the draft release
- ✅ Auto-update: `tauri-plugin-updater` against the latest GitHub release, Software Update in Settings › About (check, release notes, download and install, restart), `[general] check-for-updates` for the daily check with a notification once per version; package-manager installs, builds without the key and development builds say why they don't update
- ✅ Package manager manifests in `packaging/` (Homebrew cask, winget, Scoop, AUR `spellbar-bin`), generated by `scripts/update-packaging.mjs` from each release's checksums; the release workflow opens a pull request with them. Flatpak is left out until the platform layer can use `flatpak-spawn --host`
- Owner steps before the first public release (release blockers, docs/releasing.md): the updater key pair (public key in `tauri.conf.json`, private key as a secret), the marketplace signing key, the models release, signing certificates, making the repository public, Pages, branch protection, private vulnerability reporting and Discussions

## M9 · 1.0 polish ⏳

- ✅ Hyper key, compact mode, search history, context awareness, quick keys (BAR-11, 12, 14, 15, 16). Three interface sizes and compact mode in Settings › Appearance; ↑/↓ search history on an empty query, capped at 500 and cleared with its setting or from the privacy dashboard; the hyper key on macOS (`hidutil` + event tap), Windows (low-level hook) and X11 (keymap + XRecord/XTEST), not on Wayland, where no protocol allows it; context from the front app, a selection, the web site (told from the window title and the browser history, not read from the browser) and the git repository (from the window title and the project folders), shown as "Suggested in …" and in ranking explanations; quick key suggestions in Settings › Commands. The macOS and Windows hyper key backends have only been built by CI, not yet tried on a real keyboard
- ✅ Content search and OCR (FILE-3, FILE-5, CLIP-3). Spellbar's own full-text index (`spellbar-content`, `tantivy`) of text, Markdown, code, RTF, PDF, Office Open XML and OpenDocument files and the text in images below the indexed folders, kept up to date by the file index's watcher, read by a low-priority worker that can wait for a charger, with size, kind and folder limits in Settings › Files and on the privacy dashboard; results from it and from the system's index are merged, each file once, with the found words emphasised in the snippet. Text recognition through Vision, Windows OCR or Tesseract when installed (Settings says how to install it); copied images get their text and QR codes (`rqrr`) read into the encrypted clip, so image clips are searchable, with Copy Text, Open QR Code Link and Copy QR Code Content. Only the Tesseract path has run here; the Vision and Windows OCR backends and the macOS and Windows battery checks are built by CI but not yet tried on those systems. Words are split on spaces and punctuation, so Chinese and Japanese text is found only by whole runs. The content index is not encrypted on disk (the clipboard's text is), and scanned PDFs are not run through text recognition
- ✅ Notes (NOTE-1): plain Markdown files in a watched notes folder (`[notes] folder`, else the data folder's `notes/`), note windows with a CodeMirror 6 editor that formats as you type, clickable tasks and ⌘↵, autosave, pin on top, preview, copy as Markdown, HTML or plain text and export, banners for edits made on disk; New Note, Open Daily Note (`Daily/YYYY-MM-DD.md`), Search Notes with a preview, Open Notes, note titles in root search and the `n` scope; Settings › Notes. Tested on Linux (X11); the macOS and Windows note windows have only been built by CI
- ✅ Focus sessions (FOCUS-1): `focus 45m goal` and Start Focus Session with a goal, length and preset; block or allow presets with built-in categories, apps and sites in `focus-presets.json` and Settings › Focus; a blocked app is minimized (with an offer to quit), asked to quit or only noted; sites are recognized from the browser's window title and only get a reminder, nothing is blocked on the network; the floating focus bar with pause, +5 min, end and Quit/Allow on a blocked app; pause, extend and end commands, Focus History with totals, a notification on completion. Do Not Disturb works on GNOME only: macOS and Windows give apps no way to change it. Tested on Linux (X11) with a simulated window manager; minimizing and quitting on macOS and Windows go through the existing window APIs but have not been tried there
- ✅ Run dialog, custom window layouts, menu item search (RUN-1, WIN-3, MENU-1). The run dialog was already done in M2.5. Custom window commands (a region in percent or pixels, or a built-in position, on the current, primary or a numbered display, with its own gap) and multi-app layouts whose windows are apps, files or links, opened when missing and placed on their display; Save Window Layout keeps the open windows; all of them live in `window-layouts.toml` (reloaded on change) and are commands with aliases and hotkeys; Settings › Window Management edits them on a scale picture of each display. Search Menu Items lists the front app's menu items with their path, shortcut, check mark and disabled state and chooses one in the app; optional in root search. Menus are read through Accessibility on macOS, Win32 menus and UI Automation (menu bars, tool bars, ribbons) on Windows and global menus over D-Bus (dbusmenu) on Linux X11; GTK's own `org.gtk.Menus`, apps that draw menus inside the window and Wayland are not supported. Only the Linux paths have run here: custom commands and a layout under X11, and menu search in the real app against a test dbusmenu exporter attached to a terminal window, as no app in the test setup exports a global menu; the macOS and Windows menu and layout code is built by CI but not yet tried on those systems. Matching a file or link to its window after opening it is a heuristic (title, else the new front window)
- ✅ Workflows (FLOW-1): one TOML file per workflow in `workflows/` (documented in `schemas/workflow.v1.json`, applied on save or hand edit) with keyword (up to three arguments), hotkey, schedule (interval, time of day and weekdays, or five-field cron), file (folder, pattern, events) and clipboard (pattern) triggers; command, script, AI, template, text, regex, JSON path, filter and condition steps and copy, paste, notification, HUD, open, write-file and show-in-the-bar actions, with step outputs as `{{steps.<id>}}`, `when` conditions, filters, time limits, carry-on and cancellation, run by a Rust engine (`spellbar-flows`); runs shown in the bar or in the background with failures in the HUD, the run history in `workflow-runs.jsonl` (no text kept) and audit entries under `workflow:<id>`; Settings › Workflows edits the same file visually or as text, with live checks and test runs step by step (effects only reported unless allowed). Commands from extensions go through `SearchEngine::perform`, so their capability checks apply. Tested on Linux (X11) only; hotkey, file and clipboard triggers on macOS and Windows go through the same hotkey, `notify` and clipboard code as before but were not tried there. Schedules are not caught up beyond one run after the computer slept, and paste from a background run pastes into whatever app is in front
- ✅ Protocol adapters (EXT-9): script commands with `@spellbar.mode list` (JSON item lists, filtered by Spellbar or, with `@spellbar.filter script`, by the script for each query), `dmenu` (choices per line, the choice handed back on stdin, as an argument and in `SPELLBAR_CHOICE`) and `jsonrpc` (a JSON-RPC 2.0 process over stdio with `initialize`, `query`, `action`, `shutdown`, `refresh` and `log`; an action can replace the search text), rendered as ordinary list and detail views with Copy, Paste, Open, Reveal and run-back actions; `spellbar choose` stays the dmenu for scripts outside Spellbar. Specified in the extensions spec section 8, with examples in `examples/scripts/`. On Windows only `spellbar-platform` (scripts started through `cmd`, PowerShell, `py`, with standard input) passed the cross-check; `spellbar-builtins` could not be cross-checked here (its `ring` dependency needs a MinGW C toolchain), and nothing was run on Windows
- ✅ Sync, backups and shareable packs (SET-4, SET-5, SET-11). `spellbar-sync` with one list of which files sync, stay on the computer (`plugins.lock`, unknown files) or are never copied (`mcp-token`, now in the data folder); a line diff, a diff3-style text merge and a folder merge with per-file conflicts; git sync of the config folder through `gix` (commit, fetch, fast-forward or three-way merge, push), conflicts decided per file in Settings › Sync & Backup (this computer's, the other's, or edited text) before anything is written, tokens in the credential store or the git credential helper, SSH through the agent, at start and on a schedule; conflicted copies of sync services listed with a diff; per-computer `[machine.<name>.<table>]` overrides in `settings.toml`, layered over the per-system `[os.<os>.<table>]` ones of SET-3, with tables pinned to one computer from Settings (pinning copies the values in use); moving the config folder with a preview, a backup and a restart, remembered in the data folder's `sync.json`; `SPELLBAR_CONFIG_DIR` and `SPELLBAR_DATA_DIR`, documented but never read, now decide the folders; `.spellbar-settings` import and export with a per-file preview; scheduled backups with keep-last, daily and weekly retention, backups before every risky change, restore with a per-file diff. Packs: git repositories with `spellbar-pack.json` (`schemas/pack.v1.json`) added in Store › Packs, installed with a preview of items and conflicts, updated from new commits (automatically when nothing needs a decision), removed item by item through ownership records in `packs.toml` (items a pack replaced come back as they were), and made from chosen items with Make a Pack. `gix` cannot push, so pushing is Spellbar's own receive-pack client sending whole objects (no deltas or thin packs); it was tested against `file://` remotes (checked with `git fsck --strict`) but not yet against HTTPS or SSH hosts. Moving the config folder restarts the app, notes sync only when the notes folder is inside the config folder, and conflicted copies are recognised by their names. Tested on Linux only
- ✅ Accessibility audit and fixes (SET-9). axe-core over every window and settings page in the tests (`src/a11y.test.tsx`) and in Chromium against the development server with contrast, target sizes and a focus-ring check (`scripts/a11y-audit.mjs`), clean in light, dark and High Contrast. Screen reader announcements through lasting live regions (`announce` in `@spellbar/ui`): result counts once typing pauses, AI answers and translations by sentences, HUD messages; result sections are named groups. Tertiary text, placeholders, key caps, accent and semantic text meet AA in every built-in theme, and the theme checks warn below it. Reduced motion makes every animation instant; focus rings survive forced colors; chat and translator now follow the theme and high contrast. Fixed: the bar's confirmation dialog swallowed Tab, alert cards broke their list, unlabelled backup fields, hidden hover controls and an unusable size handle on desktop widgets and the dock, settings overlapping at 200 % zoom. Rules in the design spec section 6, the user side in the Accessibility guide. Not done: the HUD and alerts are web live regions in windows that never take focus, so screen readers that only read the focused window may miss them (native announcements would fix it); nothing was tried with a real screen reader (VoiceOver, NVDA, Orca) here
- Performance and memory audit against the 1.0 targets
- Generate the official marketplace signing key on the owner's machine, store it as a GitHub secret and pin the public key in `OFFICIAL_KEYS` and `extensions/KEYS.md` (release blocker; the owner decides when)
- Full smoke test of every feature and a UI/UX review across bar, settings, widgets and store before 1.0

## After 1.0

Semantic file search, dictation, screenshot search, automations, screen context, activity
history with undo, file shelf, game library, grid overlay, localisation.
