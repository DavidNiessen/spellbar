# Product specification

Status: draft · Owner: core team · Last updated: 2026-12-11

## 1. Vision

Spellbar is a keyboard launcher and command bar for macOS, Windows and Linux. One hotkey opens a
small, fast bar that finds apps, files, settings and answers, runs commands, and hosts an
ecosystem of plugins and widgets. Everything runs on the user's machine: no account, no server,
no subscription, and no telemetry.

It replaces the operating system's built-in search and run dialogs, and the half dozen small
utilities people install next to them: clipboard manager, text expander, window manager, emoji
picker, calculator, note scratchpad and AI chat.

## 2. Principles

These decide arguments. When two goals conflict, the earlier principle wins.

1. **Local first.** Every feature works offline and without an account. Network access is
   opt-in, per feature and per plugin, and always visible to the user.
2. **Fast, always.** The bar paints in under 50 ms (p95) after the hotkey on a warm start, typing
   never drops a frame, and the idle footprint stays within a published budget (section 7).
   Speed regressions fail CI.
3. **Keyboard first, mouse friendly.** Every action has a key, every key is discoverable.
4. **Secure by default.** Plugins run in a sandbox with declared, user-approved capabilities.
   A plugin can never do more than its manifest says.
5. **The same product on every OS.** A feature ships on all three platforms or it documents
   exactly why it can't (for example a missing OS API) and offers the closest equivalent.
6. **Calm, polished design.** Motion is quick and purposeful, layouts don't jump, nothing nags.
7. **Open.** MIT licensed, built in public, plugins and themes reviewed in the open.

## 3. Audience

- **Power users and developers** who live on the keyboard and want one tool instead of ten.
- **Linux users** who have no polished, full-featured launcher today.
- **Privacy-conscious users and companies** who cannot send clipboard, files or prompts to a
  vendor cloud.
- **Plugin authors** who want to build for a large audience with TypeScript and React.

## 4. Glossary

| Term | Meaning |
| --- | --- |
| Bar | The main launcher window. |
| Root search | The bar's first screen: one query across every source. |
| Command | Anything the user can run from root search: an app, a built-in, a plugin command, a quicklink, a snippet, a script. |
| View | A screen pushed onto the bar's navigation stack (List, Grid, Detail, Form). |
| Action | Something done to the selected item. The first action runs on ↵, the second on ⌘↵ (Ctrl+↵ on Windows and Linux); all of them are in the action panel (⌘K). |
| Plugin | A package that adds commands, widgets, AI tools and/or providers. |
| Widget | A small live card rendered in the bar's widget row, on the desktop, or in the dock. |
| Capability | A permission a plugin declares, such as `network:api.github.com` or `clipboard:read`. |
| Marketplace | A catalogue of plugins and themes in a git repository. The official marketplace is this repository; users can add others. |

Keyboard notation: ⌘ means Cmd on macOS and Ctrl on Windows and Linux unless a row says
otherwise. ⌥ is Alt.

## 5. Feature catalogue

Priorities: **P0** is required for 1.0, **P1** ships in 1.x, **P2** is later or exploratory.
Each feature has an ID used in issues, the roadmap and commit scopes.

### 5.1 Bar and root search

| ID | Feature | Pri |
| --- | --- | --- |
| BAR-1 | Global hotkey to toggle the bar (default ⌥Space; Win+Space style options on Windows; configurable, including double-tap modifiers). | P0 |
| BAR-2 | Root search across apps, commands, files, quicklinks, snippets, settings, system commands and plugin items, with grouped sections. | P0 |
| BAR-3 | Ranking: exact alias, alias prefix, fuzzy title score, keywords and subtitle, then frecency learned per query. Visible, editable learned shortcuts ("why is this first?"). Per-item reset ranking. | P0 |
| BAR-4 | Inline answers in root search: calculator, unit and currency conversion, date math, time zones, color previews and conversions, word definitions, URL, email, IP address and timestamp detection. | P0 |
| BAR-5 | Favorites pinned to the empty state, reorderable. Empty state also shows recent items and the widget row. | P0 |
| BAR-6 | Command arguments: up to three inline fields in the search bar (text, password, dropdown), Tab between them, last values remembered. | P0 |
| BAR-7 | Fallback commands when nothing matches (web search, file search, ask AI, any command that takes text), user ordered. | P0 |
| BAR-8 | Aliases and per-command global hotkeys, with an inline recorder and conflict detection. | P0 |
| BAR-9 | Action panel (⌘K) with search, sections, submenus and shortcut hints. Footer shows primary action and toasts. | P0 |
| BAR-10 | Navigation stack: Esc pops, ⌘Esc / Shift+Esc pops to root; pop to root after a configurable idle delay. | P0 |
| BAR-11 | Compact mode (search field only, expands on input) and three interface sizes. | P1 |
| BAR-12 | Search history (↑ on an empty query). | P1 |
| BAR-13 | Show on the screen with the mouse, the active window, or the primary screen. | P0 |
| BAR-14 | Hyper key: remap Caps Lock (or another key) to Ctrl+Alt+Shift+Meta, with a quick-press action such as Esc. | P1 |
| BAR-15 | Context awareness: ranking and suggested commands adapt to the frontmost app, selected text, current browser URL or git repository. | P1 |
| BAR-16 | Quick Keys: automatically suggested short aliases the user can accept or edit. | P1 |
| BAR-17 | Scoped search: a scope prefix or filter chip (apps, files, clipboard, commands, settings, emoji, ...) narrows root search to one source; scopes are discoverable with Tab. | P1 |
| BAR-18 | Activity history: a searchable log of what Spellbar did (opened, pasted, moved, trashed, ran) with undo where the action allows it. | P2 |

### 5.2 Built-in commands

| ID | Feature | Pri |
| --- | --- | --- |
| APP-1 | Applications: find and open apps (including Windows Store apps, Linux `.desktop` entries, Flatpak and Snap), reveal, copy path, quit, force quit, hide. | P0 |
| APP-2 | Per-app alias and global hotkey (toggle or always show), run as administrator, launch with arguments and environment presets. | P0 |
| APP-3 | Uninstall apps, including leftovers where the OS allows it. | P1 |
| APP-4 | Auto-quit apps after a chosen idle time. | P2 |
| APP-5 | Processes: list running processes with CPU and memory use, open ports, quit, force quit and kill process trees. | P1 |
| FILE-1 | File search with our own incremental index (names and paths), honouring `.gitignore`, `.ignore` and our own ignore file; user-chosen roots and exclusions that always apply. | P0 |
| FILE-2 | File actions: open, open with, reveal, quick look / preview pane, copy, move to trash, save as quicklink, send to AI. | P0 |
| FILE-3 | Content search (full-text index for text, Markdown, PDF, Office files) with "why this result" highlighting. | P1 |
| FILE-4 | Semantic file search using an on-device embedding model. | P2 |
| FILE-5 | OCR of images and screenshots so their text is searchable. | P1 |
| FILE-6 | OS index integration: search the contents of files through the full-text index the operating system already keeps, where one exists: a Search File Contents command, a `content:` operator, and an opt-in merge into root results. | P1 |
| FILE-7 | Search operators and natural filters: `kind:`, `ext:`, `in:`, `modified:`, `size:`, and phrases such as "pdfs from last week". | P1 |
| FILE-8 | Recent files and folders, from the OS and from Spellbar's own history. | P0 |
| FILE-9 | File shelf: collect files and text from anywhere into a temporary shelf, then drop or share them together. | P2 |
| CALC-1 | Calculator: natural expressions, functions, bases, fractions, percentages, history. ↵ copies, ⌘↵ pastes. | P0 |
| CALC-2 | Units (including CSS px/rem/em), time zones by city, date and duration math, Unix timestamps. | P0 |
| CALC-3 | Currency and crypto conversion from a cached public rates feed (opt-in network). | P1 |
| CLIP-1 | Clipboard history: text, rich text, images, files, links, colors. Search, filter by type, pin, paste as plain text, paste sequentially. | P0 |
| CLIP-2 | Privacy: skip password managers and concealed or transient clipboard types, per-app exclusions, retention period, encryption at rest. | P0 |
| CLIP-3 | OCR of copied images; QR code reading. | P1 |
| SNIP-1 | Snippets with keyword expansion in any app, delimiters, per-app exclusions, import and export. | P0 |
| SNIP-2 | Dynamic placeholders: `{clipboard}`, `{date}`, `{time}`, `{uuid}`, `{selection}`, `{cursor}`, `{argument}`, `{snippet}`, `{calculator}`, `{random}` with offsets, formats and modifiers (`uppercase`, `lowercase`, `trim`, `percent-encode`, `json-stringify`). Shared by snippets, quicklinks and AI commands. | P0 |
| LINK-1 | Quicklinks: URLs, file paths and deep links with `{argument}` templates, open-with, preset search engines. | P0 |
| WIN-1 | Window management: halves, thirds, quarters, sixths, maximize, center, restore, move between displays, gaps. | P0 |
| WIN-2 | Window switcher across all apps and desktops. | P0 |
| WIN-3 | Custom window commands and multi-app layouts (each slot can launch an app, file or URL). | P1 |
| WIN-4 | Grid overlay to place a window by picking a region. | P2 |
| MENU-1 | Search the frontmost app's menu items (macOS menu bar, Windows UI Automation, Linux global menus where exposed). | P1 |
| EMOJI-1 | Emoji and symbols grid with search, custom keywords, skin tones and pins. | P0 |
| SYS-1 | System commands: lock, sleep, restart, shut down, log out, empty and open trash, toggle dark mode, eject disks, volume and media controls, show desktop, toggle hidden files and desktop icons, quit all apps, keep awake for a duration. Platform-specific extras (for example Wi-Fi, Bluetooth, night light, audio input and output device) where the OS exposes them. | P0 |
| SYS-2 | OS settings search: every settings page of the operating system (system settings panes, `ms-settings:` pages, desktop control panels) is a command that opens that page directly. | P0 |
| SYS-3 | OS automations: run the user's automations from the bar, with input (for example the macOS Shortcuts app); on other systems the same role is filled by script commands. | P1 |
| RUN-1 | Run dialog replacement: executables, paths, environment variables, OS settings URIs, shell commands with history. | P1 |
| NOTE-1 | Notes: floating Markdown notes with tasks, pins, search, daily note, export. Stored as plain Markdown files. | P1 |
| FOCUS-1 | Focus sessions: goal and duration, block or allow lists for apps and sites, floating focus bar. | P1 |
| CAL-1 | Calendar: upcoming events and "join next meeting" from local calendar sources (macOS EventKit, Windows calendar, ICS/CalDAV files and URLs). | P1 |
| CONTACT-1 | Contacts: search the OS address book or vCard files; copy, email, call or message through the default handlers. | P1 |
| DICT-1 | Dictionary: definitions, synonyms and spelling suggestions from the OS dictionary where available, otherwise from an optional downloadable offline dictionary pack. | P1 |
| COLOR-1 | Color picker: pick a color from anywhere on screen, keep a color history, convert between HEX, RGB, HSL, OKLCH and CSS names, and check contrast. | P1 |
| TEXT-1 | Text tools on the selection or clipboard: change case, trim, sort and dedupe lines, count, encode and decode (Base64, URL, HTML), format and minify JSON, hashes, slugify. Generators: UUID, password, lorem ipsum, random number. | P1 |
| TIMER-1 | Timers, stopwatch and alarms ("timer 10m tea" from root search), with notifications and a widget. | P1 |
| BROWSE-1 | Browser bookmarks and history from local browser profiles, and open tabs through an optional companion browser extension. | P1 |
| DEV-1 | Developer projects: find git repositories and open them in the user's editor or terminal; SSH hosts from the SSH config. | P1 |
| SHOT-1 | Screenshot search with OCR over watched folders. | P2 |
| SCRIPT-1 | Script commands: any executable with a metadata header becomes a command (output modes: full, compact, silent, inline). | P0 |
| GAME-1 | Game library search across installed launchers, with a game mode that pauses hotkeys. | P2 |

### 5.3 Plugins, widgets and marketplace

Detailed in [extensions.md](extensions.md).

| ID | Feature | Pri |
| --- | --- | --- |
| EXT-1 | TypeScript + React plugin SDK with List, Grid, Detail, Form, ActionPanel, toasts, HUD, alerts, navigation, preferences, storage, cache. | P0 |
| EXT-2 | Sandboxed runtime with memory and CPU limits; a misbehaving plugin can't freeze or crash the bar. | P0 |
| EXT-3 | Capability permissions declared in the manifest, approved on install, re-approved when an update widens them, revocable at any time. | P0 |
| EXT-4 | Command modes: view, no-view, background (interval refresh), tray / menu bar item. | P0 |
| EXT-5 | Widgets: in-bar widget row, desktop widgets and a dock, built from widget templates or a sandboxed custom canvas. | P0 |
| EXT-6 | Developer tooling: project generator, hot reload, typed SDK, lint, test runner with a mock host, permission linter. | P0 |
| EXT-7 | Official marketplace in this repository: submissions by pull request (source in the repo or a pinned external repository), automated validation, reproducible builds, signed and attested packages, in-app store with permission disclosure. | P0 |
| EXT-12 | User-added marketplaces from any git repository or local folder, browsed and updated in the app like the official one. | P0 |
| EXT-13 | Direct installs from a git repository, a local folder or a bundle file, recorded in a syncable lock file. | P0 |
| EXT-8 | OAuth helper using PKCE and a loopback redirect (no vendor proxy). | P1 |
| EXT-9 | Protocol adapters so existing scripts work unchanged: script commands, JSON list scripts, JSON-RPC over stdio, dmenu. | P1 |
| EXT-10 | Themes: CSS token themes, theme editor, themes in the marketplace. | P1 |
| EXT-11 | Privacy dashboard: per-plugin log of network hosts, clipboard reads, file access and AI calls, with a kill switch. | P0 |

### 5.4 AI (on-device)

Detailed in [ai.md](ai.md).

| ID | Feature | Pri |
| --- | --- | --- |
| AI-1 | Model manager: download, verify and update models published on this repository's GitHub releases; hardware check; remove to free space. | P0 |
| AI-2 | Quick AI: Tab on any query asks the local model; answer streams in the bar; continue in chat. | P0 |
| AI-3 | AI chat window: history with search, branches, attachments (files, clipboard, selection, notes), Markdown rendering. | P0 |
| AI-4 | AI commands: prompt templates with placeholders that run on selected text and can replace it in place. Built-ins: improve writing, fix grammar, summarise, explain, change tone, translate. | P0 |
| AI-5 | Tools: plugins expose typed tools the model can call, gated by the same capability broker, with confirmation for destructive tools. | P1 |
| AI-6 | MCP: use local MCP servers as tool sources, and expose selected tools to other local agents on a localhost endpoint. | P1 |
| AI-7 | Optional bring-your-own provider (any OpenAI-compatible endpoint, including local servers). Off by default, never required. | P1 |
| AI-8 | Offline dictation with an on-device speech model. | P2 |
| AI-9 | Offline translation (AI-4 based) and inline "… in German" from root search. | P1 |
| AI-10 | Automations: scheduled prompts and workflows that run locally. | P2 |
| AI-11 | Presets: saved assistants with their own model, instructions, tools and attachments, available in chat and as commands. | P1 |
| AI-12 | Screen context: attach the frontmost window's text (via accessibility or OCR) or a screenshot to a prompt, only when the user asks. | P2 |

### 5.5 Workflows

| ID | Feature | Pri |
| --- | --- | --- |
| FLOW-1 | Workflows: chain a trigger (hotkey, keyword, schedule, file change, clipboard change) through steps (plugin commands, scripts, AI prompts, transforms) to actions, edited visually and stored as a plain text file. | P1 |

### 5.6 Settings, data and platform

| ID | Feature | Pri |
| --- | --- | --- |
| SET-1 | Settings window: general, appearance, hotkeys and aliases (one table), extensions tree with per-command settings, per-feature pages, search. | P0 |
| SET-2 | Onboarding: pick hotkey, grant OS permissions lazily with deep links, choose file roots, optional AI model download. | P0 |
| SET-3 | Plain-text configuration (TOML) in one folder, hot reloaded, with per-OS overrides. Secrets stay in the OS keychain. | P0 |
| SET-4 | Sync by pointing the config folder at any synced folder or git repository; settings import and export. | P1 |
| SET-5 | Automatic local backups. | P1 |
| SET-6 | Deep links (`spellbar://`) to open commands with arguments. | P0 |
| SET-7 | CLI: `spellbar toggle`, `spellbar run <command>`, and a dmenu-compatible mode reading choices from stdin. | P0 |
| SET-8 | Auto-update from GitHub releases with signature verification (can be disabled; also distributed through package managers). | P0 |
| SET-9 | Accessibility: screen reader labels and announcements, high-contrast themes, reduced motion, full keyboard operation of settings. | P0 |
| SET-10 | Localisation framework; English at 1.0, community translations after. | P1 |
| SET-11 | Shareable packs: export quicklinks, snippets, script commands, AI commands and themes as a pack in a git repository that teammates add like a marketplace, without any server. | P1 |

## 6. What sets Spellbar apart

1. **Truly cross-platform**, including Wayland on Linux (desktop portal hotkeys, layer-shell
   overlay, a CLI toggle fallback for any compositor).
2. **Free and local.** AI, sync, themes, unlimited clipboard history and custom window layouts
   are not paywalled because there is no server to pay for.
3. **Sandboxed plugins with real permissions**, shown before install, enforced at runtime,
   and logged in the privacy dashboard.
4. **On-device AI** with tool calling into plugins, no account and no usage credits.
5. **Widgets everywhere**: in the bar, on the desktop, and in a dock.
6. **Workflows** that chain commands, scripts and AI without code.
7. **Transparent ranking**: the bar explains why a result is first and lets you change it.
8. **Your config is files**: readable, diffable, syncable with anything.
9. **Open, verifiable marketplaces**: official plugins are built from reviewed source by CI and
   signed with a public attestation the app checks before installing; anyone can publish a
   marketplace from a git repository, and users add it in one step.
10. **A published performance budget** enforced in CI.

## 7. Quality targets for 1.0

| Metric | Target |
| --- | --- |
| Hotkey to first paint, warm (p95) | ≤ 50 ms macOS and Windows, ≤ 80 ms Linux |
| Keystroke to updated results, 10k items (p95) | ≤ 16 ms |
| Cold start to ready | ≤ 1.5 s |
| Idle memory, no AI model loaded, 10 plugins installed | ≤ 150 MB total |
| Installer size, excluding models | ≤ 25 MB |
| Crash-free sessions | ≥ 99.9 % (measured locally, opt-in crash reports only) |
| Accessibility | WCAG 2.2 AA for all app surfaces |
| Test coverage of core crates | ≥ 80 % lines |

The performance targets are measured by `pnpm perf` and enforced in CI by the `perf` workflow
(architecture §11, "Performance harness").

## 8. Platforms

| OS | Minimum | Notes |
| --- | --- | --- |
| macOS | 13 Ventura, Apple Silicon and Intel | Non-activating panel over full-screen apps; native vibrancy. |
| Windows | 10 22H2 and 11, x64 and ARM64 | Mica (11) or acrylic (10); WebView2 Evergreen. |
| Linux | Ubuntu 22.04+, Fedora 40+, Arch; X11 and Wayland | AppImage, deb, rpm, AUR; layer-shell where supported; portal hotkeys. |

## 9. Non-goals

- A hosted service of any kind: no accounts, cloud sync, telemetry backend or AI proxy.
- Mobile apps.
- Paid tiers or feature gating.
- Running plugins written for other launchers' proprietary APIs.
