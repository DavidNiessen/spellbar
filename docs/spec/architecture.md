# Architecture

Status: draft · Last updated: 2026-12-12

This document describes how Spellbar is built and why. Feature IDs refer to
[product.md](product.md).

## 1. Stack

| Layer | Choice | Why |
| --- | --- | --- |
| App shell | **Tauri 2** (Rust) | One codebase for macOS, Windows and Linux; system webview keeps installers small (target ≤ 25 MB); Rust gives us direct OS APIs, memory safety and predictable performance. |
| UI | **React 19 + TypeScript (strict) + Vite** | Mature ecosystem, the same component model plugin authors use, fast HMR. |
| Styling | CSS custom properties (design tokens) + CSS Modules | Themes are token sets, no runtime styling cost, works in the website too. |
| Motion | CSS transitions and the Web Animations API; `motion` for spring and layout animations | Compositor-only animations (transform, opacity) for 60–120 fps. |
| IPC types | `tauri-specta` | Rust types are the source of truth; TypeScript bindings are generated and checked in CI. |
| Search | `nucleo` fuzzy matcher, own ranking | Fast, Unicode-aware, used in production editors. |
| Storage | SQLite (`rusqlite`, bundled) with migrations | Frecency, history, clipboard and index metadata in one robust local file. |
| File index | `ignore` + `notify`, own in-memory name index; `tantivy` for the content index | Gitignore-aware crawl, live updates; names searched by substring in milliseconds at about 50 bytes per file; file contents searched by words in Spellbar's own full-text index (see 5.1). |
| Plugin runtime | **QuickJS** (`rquickjs`) in a sidecar process | About 1 MB, millisecond startup, hard memory and CPU limits, no ambient I/O. |
| AI | `llama.cpp` (`llama-cpp-2`) in a sidecar process | Broadest hardware support (Metal, Vulkan, CUDA, CPU), GGUF models, grammar-constrained output for reliable tool calls. |
| Secrets | OS keychain (`keyring`); an encrypted file where there is none | Never written to config files. |
| Website | Astro + Starlight | Static output for GitHub Pages; docs, landing and marketplace from one build. |
| Tooling | pnpm workspaces, Cargo workspace, Biome, rustfmt, clippy, Vitest, Playwright, cargo-nextest | Fast, few tools, one command per job. |

## 2. Repository layout

```
apps/
  desktop/                 Tauri app
    src/                   React UI (bar, settings, chat, notes, widgets)
    src-tauri/             Rust entry point, windows, commands, wiring
crates/
  spellbar-core/           command registry, search providers, ranking, frecency, view host
  spellbar-builtins/       built-in commands (emoji picker, system commands, settings pages, web search…)
  spellbar-calc/           calculator: parser, evaluator, units, dates, currencies
  spellbar-emoji/          emoji and symbol data (Unicode, CLDR), search, skin tones
  spellbar-placeholders/   template placeholders shared by snippets, quicklinks, AI commands
  spellbar-index/          file crawler, watcher and name index (full-text index later)
  spellbar-platform/       OS integration behind traits (one module per OS)
  spellbar-store/          SQLite schema, migrations, encryption at rest
  spellbar-config/         user-editable files: atomic writes, hot reload (settings schema later)
  spellbar-plugin/         plugin manifest and validation, plugin folders, host protocol, host supervisor
  spellbar-broker/         capability model, permission checks, plugins.lock, audit log
  spellbar-market/         marketplaces: formats, built-in git client, packages, signatures, store
  spellbar-plugin-host/    sidecar: QuickJS runtimes, module loader, host API
  spellbar-ai/             AI: sidecar protocol and supervisor, model manifest and downloads, chat history, external providers
  spellbar-ai-host/        sidecar: llama.cpp inference
  spellbar-mcp/            Model Context Protocol: client (stdio, Streamable HTTP) and the local server
  spellbar-protocol/       items, arguments and views shared by the app, built-ins and plugins
  spellbar-flows/          workflows: the file format, checks, transforms, schedules, the run engine, run history
packages/
  api/                     @spellbar/api — plugin SDK (components, hooks, host APIs)
  cli/                     @spellbar/cli — spellbar-plugin: create, dev, build, lint, test, pack, marketplace
  ui/                      @spellbar/ui — design tokens and shared components
extensions/                official marketplace: in-repo plugins, contribution guide
themes/                    official marketplace themes (theme.json, README, CHANGELOG, metadata/)
models/                    model manifest published with model releases
website/                   landing page, docs, API reference and marketplace pages (GitHub Pages)
docs/spec/                 specifications
schemas/                   JSON Schemas (plugin manifest, marketplace, catalogue, plugins.lock, theme, workflow), published with the site
examples/plugins/          example plugins, loadable as development folders
examples/scripts/          example adapter scripts (list, dmenu, JSON-RPC)
examples/workflows/        example workflow files
spellbar-marketplace.json  official marketplace's catalogue (the repository is the marketplace)
scripts/marketplace/       pnpm marketplace:check, the submission checks
scripts/publish-models.mjs puts models on a GitHub release and writes models/manifest.json
```

## 3. Process model

```
┌──────────────────────────────── main process (Rust) ───────────────────────────────┐
│ window manager · hotkeys · platform services · search core · index · config · store │
│ capability broker · update checker · IPC router                                     │
└───────┬───────────────────────┬─────────────────────────────┬──────────────────────┘
        │ Tauri IPC             │ stdio, framed JSON          │ stdio, framed JSON        
┌───────▼────────┐   ┌──────────▼──────────────┐   ┌──────────▼──────────────┐
│ webviews       │   │ plugin host (sidecar)   │   │ AI runtime (sidecar)    │
│ bar (pre-warm) │   │ one thread and QuickJS  │   │ llama.cpp, embeddings   │
│ settings, chat │   │ runtime per plugin      │   │ loaded on demand,       │
│ notes, widgets │   │ restarted on crash      │   │ unloaded when idle      │
└────────────────┘   └─────────────────────────┘   └─────────────────────────┘
```

- **Main process** owns every privileged operation. Webviews and sidecars ask; the main
  process decides.
- **Webviews** only render and handle input. The bar webview is created at startup, kept
  hidden and warm, and shown on the hotkey. Other windows are created on first use and
  destroyed after an idle period to keep memory low.
- **Plugin host** runs plugin JavaScript. It has no direct OS access: every host API call
  (fetch, clipboard, files, shell, AI) is a message to the main process, checked by the broker.
  A crash or runaway plugin takes down at most the host, which the main process restarts;
  the bar never freezes.
- **AI runtime** is separate because model memory is large and native inference code is the
  most likely thing to crash. It starts on the first AI request and exits after a configurable
  idle time (default 5 minutes). Section 3.2 describes it.

### 3.1 Deep links and the command line

Other apps and scripts reach the running app in two ways (SET-6, SET-7): `spellbar://` links and
the `spellbar` command line. Both become one `Request` (show, hide, toggle, search, run an item,
a plugin command, the store) with an **origin**, link or command line, which decides what it may
do without asking. The URL grammar, the CLI parser and the planning are pure Rust in the
desktop crate (`links`, `cli`), tested without a window; `route` carries requests out.

**Link grammar.** The scheme is the brand slug (`spellbar`, renamed with the brand), registered
from `plugins.deep-link` in `tauri.conf.json`: the bundler writes `CFBundleURLTypes` on macOS,
the `.desktop` `MimeType` on Linux and the registry keys in the Windows installers;
development builds and AppImages register it at start (`tauri-plugin-deep-link`).

| Link | Does |
| --- | --- |
| `spellbar://` or `spellbar://show` | Shows the bar. |
| `spellbar://hide`, `spellbar://toggle` | Hides or toggles it. |
| `spellbar://search?q=<text>` | Shows the bar searching for the text (`query=` also works). |
| `spellbar://commands/<provider>/<key>?<arguments>` | Runs the root item `<provider>:<key>` (app, command, quicklink, snippet, script command…). |
| `spellbar://settings` or `spellbar://settings/<page>` | Opens the settings window, at a page (section 8.1). |
| `spellbar://onboarding` | Opens the onboarding window at its first step (section 8.1). |
| `spellbar://extensions/<publisher>/<plugin>/<command>?<arguments>` | Runs the plugin command `plugins:<publisher>.<plugin>/<command>`; `extensions/<plugin-id>/<command>` works too. From a link it always asks first, like script commands. |
| `spellbar://extensions/<plugin-id>` | Opens the plugin's settings in Settings › Extensions (`ShowSettingsPage` with the row `plugin-<id>`); a plugin that is not installed is a failure HUD. |
| `spellbar://store`, `spellbar://store/<marketplace>[/<plugin-id>]` | Opens Settings › Store, at a marketplace's tab or a plugin's page (extensions spec, section 7). Never installs by itself. |

Path parts and values are percent-encoded, `+` is a space in values, and the key is the rest
of the path, so keys containing `/` (script paths) work encoded or not. Arguments are filled
by name (`?query=hello`, the `ArgumentSpec` name) or by position (`argument1` to
`argument3`); unknown parameters, unknown arguments, a value given twice and dropdown values
outside the options are errors. Links longer than 16 KiB are refused.

**Running an item.** The item is looked up in its provider's snapshot (waiting up to ten
seconds after the app started, while apps and scripts load). Then:

1. If a required argument has no value, nothing runs: the bar opens with the item alone at
   root search, selected, its fields filled with the link's values (remembered values only for
   fields the link left empty) and the first missing one focused.
2. Otherwise, a request from a **link** for an item that runs code or changes things (script
   commands, system commands, snippets, files, a destructive primary action) opens the bar the
   same way with the question “Run “X” from a link?”. Agreeing runs the primary action as if
   started in the bar, so the command's own confirmation still follows.
3. Otherwise the primary action runs with exactly the values given (never remembered ones).
   Its outcome is carried out outside the bar: a view or a confirmation the action asks for
   opens the bar, toasts become HUD messages, copy and paste work as usual.

The **command line** is trusted like the user typing in the bar (only local programs can use
it), so step 2 does not apply; actions keep their own confirmations. Failures (unknown item,
bad link, unknown argument) show a failure HUD and, on the command line, go to stderr with
exit code 1. Root items offer **Copy Deep Link** (`mod+shift+.`), which copies the link with
the values typed into the item's fields, leaving out passwords; answers, files and folders have
none, since they do not stay the same.

**Command line.** `spellbar` without arguments starts the app or shows the bar of the running
one; `spellbar <link>` is how the OS hands links over; `spellbar toggle|show|hide`, `spellbar run
<item-id|link> [values…]` (values fill arguments in order), `spellbar search <query…>` and
`spellbar choose` (alias `dmenu`), `spellbar settings [page]` and `spellbar onboarding` are commands. `--toggle` keeps working.

**Control socket.** The running app listens on a local socket of the current user: a Unix
domain socket in `$XDG_RUNTIME_DIR/spellbar/` (else a `0700` folder in the temporary folder) on
Linux and macOS, checked for the peer's user ID, and the named pipe `spellbar-control-<user>` on
Windows (default pipe access: only its owner can write; remote clients are rejected). Each
connection carries one exchange of newline-delimited JSON with a protocol version. The command
line sends its request and exits with the answer; when nothing listens it starts the app in the
background with the same arguments and `--in-process`, so that copy carries them out and the
terminal is free at once. The single-instance plugin still forwards the arguments of a plain
second launch. A socket rather than single-instance forwarding because `choose` needs an
answer, and because connecting takes milliseconds while a second process would start the
webview runtime just to hand over its arguments.

**Choose.** `spellbar choose [--prompt TEXT] [--multi]` reads lines from stdin (blank lines
dropped, at most 100,000), starts the app if needed and waits until it listens, then sends
them. The bar opens with a filtered list; ↵ picks a line (with `--multi`, ↵ marks lines and
⌘↵/Ctrl+↵ finishes, taking the selected line when none is marked). The connection stays
open until the user decides: the chosen lines go to stdout and the exit code is 0; leaving the
list, hiding the bar or closing the view answers “cancelled” (exit code 1); errors exit with 2.
If the program goes away first (Ctrl+C), the app sees the connection close and drops the
choice, and the list says it no longer waits.

**Develop.** `spellbar-plugin dev` (section 6.3) opens a long-lived exchange:
`{"version":1,"message":{"type":"develop","folder":"/abs/path"}}`. The app loads the folder
next to the development folders of `settings.toml`, without writing that file, and answers
`{"type":"status","status":{"plugin":{"id","name","version","commands"},"problems":[…],"rendered":n,"closed":n}}`
(`plugin` is null and `problems` lists why when the folder cannot load). The client then
sends `{"type":"reload"}` after each build and gets a status back for each; meanwhile the app
streams `{"type":"log","log":{"plugin","level","message"}}` for the plugin's `console` calls
and failures. Closing the connection unloads the folder. A folder without `spellbar.json` is
refused with an `error` message.

### 3.2 On-device AI

Everything runs on the computer: the app never sends a question, an answer or a chat to a
server, and the only network requests are the model downloads and the manifest refresh the
user starts (or `[ai] download-model` asks for).

**Inference: llama.cpp linked into a sidecar.** `spellbar-ai-host` links llama.cpp through
`llama-cpp-2`, built from source with CMake: Metal on macOS, the CPU everywhere, and Vulkan or
CUDA where `scripts/build-sidecars.mjs --ai-gpu vulkan|cuda` builds them in. Linking was
chosen over bundling the `llama-server` executable: one small binary per platform built by
Cargo like the plugin host, a protocol of our own (streaming, cancellation, a load per
request) instead of an HTTP server on a local port, the same code in tests (a generated tiny
GGUF runs in the crate's tests in under a second), and no second build system to ship. The
price is that a llama.cpp update is a crate update. The sidecar sits next to the app's
executable (`externalBin` in `tauri.sidecars.conf.json`; `SPELLBAR_AI_HOST` points elsewhere
for development) and holds no state: it loads the model a request names.

**Protocol.** Frames are a 4-byte big-endian length and a JSON message (at most 16 MiB), like
the plugin host's (section 6.2). The app sends `hello` and the host answers with its protocol
version (2) and its inference backends (`CPU`, `Metal`, `Vulkan0`…). A `generate` call names
the model file, context length, threads and whether to use the GPU, the messages and the
sampling (temperature, top-p, seed); the host loads the model if it is not the one it holds,
fits the conversation into the context (it keeps the system message and the newest message
and drops the oldest turns; a message too long for the context fails with how many tokens it
has), applies the model's chat template (ChatML when it has none), and streams `token`
messages, whole UTF-8 characters only, until `done` with the reason (stop, length,
cancelled, toolCalls), the token counts, how many messages were dropped and the speed.
`cancel` stops a call between two tokens; `unload` frees the model; `shutdown` exits. One
call runs at a time.

A `generate` call may name `tools` (name, description, JSON Schema of the input) and a
`constraint` (`{"kind": "json", "schema": …}`). Messages may have the role `tool` (a result,
with the `toolCallId` it answers) and answers may carry `toolCalls` (`id`, `name`,
`arguments` as JSON text). The host writes tools, calls and results into the prompt in the
format of `spellbar_ai::tools` (tools listed in the system message, `<tool_call>` and
`<tool_response>` tags), samples with a grammar made by llama.cpp's JSON-Schema converter
(lazy, triggered by `<tool_call>`, for tools; for the whole answer with a constraint), strips
each call out of the streamed text and lists them in `done` with the reason `toolCalls`.

**The tool loop** (`spellbar_ai::agent`) runs one answer on a thread of its own over any
`Backend` (the sidecar, another provider, a scripted one in tests): it asks the model, checks
each call's arguments against the tool's schema (`jsonschema`), lets the `Toolbox` decide
(asking the user when the tool's policy says so) and run it, sends the results back and asks
again; at most 6 model calls, the last without tools. Results are cut at 12 000 characters.
Every finished message (an answer, an answer that calls tools, a tool's result) is reported
as it ends, so the chat saves it at once; a `CancelToken` stops the loop between tokens,
while a card waits, or before the next step.

**Supervision** (`spellbar_ai::AiHost`) follows the plugin host's (section 6.3): the sidecar
starts on the first request; when it exits, the call in flight fails and the next one starts
it again after 250 ms to 30 s of backoff (reset after a minute up), never waiting more than
2 s; a call without a token for 3 minutes is stuck in native code and the sidecar is killed.
After `[ai] idle-minutes` without a call the sidecar is shut down, which frees the model's
memory; a changed model, context, thread or GPU setting does the same. Before a load the app
checks that the model fits: the file plus about 64 KiB per token of context plus 300 MiB must
stay under `[ai] memory-limit-gb`, or 80% of the computer's memory.

**Models and releases.** `models/manifest.json` (format 1) lists the models: ID, title,
family, licence (SPDX ID and text URL), quantization, trained context, memory it needs,
capabilities (chat, tools, vision, embeddings) and files with size and SHA-256. Every file
URL must start with this repository's releases (`https://github.com/DavidNiessen/spellbar/releases/download/`);
the app refuses any other. The manifest is built into the app and refreshed on request from
the repository's default branch; a refreshed copy is kept in the models folder and used when
it is valid and not older than the built-in one. `scripts/publish-models.mjs` computes sizes
and checksums, names the files after the model (`chat-small.Q4_K_M.gguf`; llama.cpp split
names for parts, since release assets stay under 2 GiB), points every URL at the new
`models-YYYY.MM` release, and with `--upload` creates it and uploads the files and licences
with `gh`. `SPELLBAR_AI_MANIFEST` replaces the manifest for development, where `file://`
URLs and paths are allowed.

**Downloads** (`spellbar_ai::models`) go to `models/` in the data folder. A file downloads to
`<name>.part` and continues from there with an HTTP range request (a server that ignores it
starts over); the SHA-256 is computed while it downloads and checked at the end, then the file
is renamed and recorded in `installed.json` with its checksum, so a manifest with new files
shows the model as having an update. Before starting, the free space must hold the rest plus
512 MB. Cancelling keeps the part for the next try; deleting removes the model's files. The
recommended model is the largest whose memory need fits the computer; the model in use is
`[ai] model`, or the best installed one.

**In the bar** (`spellbar_builtins::ai`): Tab on a query that names no scope runs `ai:ask`
(Quick AI): its view streams the answer as Markdown, ↵ continues in the chat window, ⌘↵ copies.
The writing tools (fix spelling and grammar, improve, shorter, longer, change tone,
summarise, explain, translate) read the selection (else the clipboard), and their view shows
a rewrite's changes word by word, with Replace Selection, Paste and Copy. The user's commands
live in `ai-commands.toml` (section 8.1); their prompts use the shared placeholders. Closing a
view stops its answer.

**Translation** (AI-9, `spellbar_builtins::ai::translate`) has three entries: the Translate
command (text and an optional language), `translate <text> to <language>` in root search (an
inline answer; `into` and `in` work too, with English, native names or codes), and Translate
Selection among the writing tools. Each opens an answer view whose request carries a JSON
Schema constraint (`detected`, then `translation`), so the model's output is valid JSON
token by token; the view reads the translation out of the partial JSON while it streams and
shows the detected language as "From". The target is `[ai] translate-to`, else the system's
language; text already in it goes into English (or, for English, the system's other
language).

**External providers** (AI-7, `spellbar_ai::providers`) are optional. Settings › AI ›
Providers adds a provider of one of four kinds: OpenAI-compatible (`POST
{base}/chat/completions`), Anthropic-compatible (`POST {base}/v1/messages`), and Ollama and LM
Studio on this computer through their OpenAI-compatible APIs. Each has a name, a base URL and
a model; its API key lives in the system's credential store (`ai-provider-key:<id>`), or
where there is none in the encrypted secrets file, never in a config file. Answer With picks the provider per feature (`chat`, `quick-ai`, `commands`,
`translate`, `extensions` for plugins' `AI.ask`, the request's `feature`); a feature without one uses the on-device model, which
stays the default. `AiRuntime::generate` sends a request whose feature has a provider to it
instead of the sidecar: on its own thread, streaming server-sent events into the same `Sink`,
with tools in the API's own format and a JSON Schema constraint as `response_format` or
`output_config.format`. Its call IDs start at 2^48 so cancelling knows where a call runs, and
cancelling ends the call at once. A provider whose URL's host is not this computer is marked
"Leaves this computer" in Settings, the chat composer and the privacy dashboard, and must use
`https://`. Every request is in the audit log under `ai.provider` with the provider, model,
feature and host, never the text.

**Presets** (AI-11, `spellbar_ai::presets`) are named assistants in `ai-presets.json`: a name,
instructions (the system prompt), an on-device model or an external provider, a temperature
and the tools the model may call in chat (all when not listed). Each is an "Ask <name>"
command in the bar (`ai-presets:<id>`, Quick AI with the preset) and a choice in the chat
window's header, kept with the conversation (`conversations.preset`, schema 3). A request
carries the preset's ID; `AiRuntime::generate` answers it with the preset's provider, else its
model, else the feature's provider or the default model, and uses the preset's temperature
unless the request sets one. A chat's own instructions win over the preset's. Share copies a
preset as a JSON document (`"kind": "spellbar-ai-preset"`, without its ID) to the clipboard;
Import from Clipboard adds it under a new ID, and Settings names what it refers to that this
computer lacks (a provider, a model or tools), which then fall back to the defaults.

**The chat window** (label `chat`, `chat.html`) lists conversations from `ai-chats.sqlite` in
the data folder (or a database in memory when `[ai] keep-chats` is off), searched by title and
message text. A message is saved before the model starts and the answer when it ends, also
when stopped part way; regenerating replaces the last answer. Each chat has optional
instructions (its system prompt); attachments (the clipboard, or the selection offered when
the chat opens from the bar) are sent in front of the message in fenced blocks. Answers stream
to the window as `chat-stream` events.

Chat answers run through the tool loop with the tools of the `ToolHub`
(`spellbar_builtins::ai::tools`, section 3.3). Calls and results are stored with the
conversation (schema 2: an `extra` JSON column with an answer's `calls` or a result's `run`:
call ID, tool name and title, source, arguments, status `done`, `failed` or `denied`), and the
window shows each as a folded card with its arguments and result. A call that needs approval
sends a `chat-stream` event with the card (`chat_get` answers it too, so the window shows it
again after switching chats); `chat_tool_decide` answers it with `allow`, `alwaysAllow` or
`deny`, and stopping the answer denies it. Regenerate removes everything after the last
question, tool calls included.

### 3.3 AI tools

`ToolHub` (`spellbar_builtins::ai::tools`) gathers the tools from its providers each time a
chat answers: `SpellbarTools` (Spellbar's own, reaching the app through the `Services` the
desktop implements over `AppState`) and `PluginTools` (each tool of a loaded, enabled plugin
whose `ai.tools` and listed capabilities are not revoked). A tool has a stable key
(`spellbar:<id>`, `plugin:<plugin>/<tool>`, `mcp:<server>/<tool>`), a model-facing name made
unique and valid, a title, a source, the capabilities it reaches in words, a default policy
and a runner. The user's policies live in `ai-tools.json` in the config folder (section 8.1).

For each call, the hub's toolbox decides by the policy: `allow` runs it, `off` tools are never
offered, `ask` and `ask-once` (once per conversation, forgotten when the app quits) send a
`ToolCard` to the chat window and wait for Allow Once, Always Allow (sets the policy to
`allow`) or Don't Allow. A plugin tool whose capabilities are still undecided always asks; its
card lists them, and allowing approves them in the broker. A plugin tool runs in the plugin
host in `tool` mode (protocol 4): the host imports `dist/tools/<name>.js`, calls its default
export with the arguments and answers `RunOutcome::Value` with the JSON result. Like a
background run it cannot prompt, so a capability it did not list is refused. Every decision
and run is recorded in the broker's audit log (`ai.tools`, the tool's title, its owner).

**MCP** (`spellbar-mcp`, AI-6) is implemented in the repository on `std` threads and `ureq`,
with no async runtime. `Client` speaks JSON-RPC over stdio (one message per line; the
server's `ping` is answered, its notifications reach a listener, standard error is logged and
its last line explains a crash) or Streamable HTTP (a POST per message, answered with JSON or
an event stream; `Mcp-Session-Id` and `MCP-Protocol-Version` are sent back; no proxy for
servers on this computer). It sends `initialize` with 2025-11-25 and accepts the versions it
knows; a server that answers "method not found" is used statelessly. A cancelled or timed-out
call sends `notifications/cancelled`. `McpManager` (`spellbar_builtins::ai::mcp`) keeps one
connection per enabled server from `mcp.json`, made on its own thread and replaced when the
entry changes, and lists tools again on `notifications/tools/list_changed`; `McpTools` offers
them to the `ToolHub`.

Spellbar's own server (`spellbar_mcp::Server`) is a small HTTP/1.1 server on `127.0.0.1`: one
request per connection, `Content-Length` bodies up to 4 MiB, JSON answers only. It refuses
requests without the bearer token (`mcp-token` in the data folder, made on first start and
readable only by the user), with a `Host` other than `127.0.0.1:<port>` or `localhost:<port>`,
or with an `Origin` from elsewhere, so web pages cannot reach it. `initialize` records the
client's name; `tools/list` and `tools/call` answer only clients the user approved
(`LocalTools`), offering the exposed Spellbar tools that are not off, checked against their
schema and audited with the client's name.

## 4. Search pipeline

1. The bar sends `search(query, seq)` on every keystroke. Rust does all matching; the UI
   never filters large lists itself.
2. **Synchronous providers** (apps, commands, quicklinks, snippets, settings, system commands,
   favorites, calculator) answer from in-memory snapshots. Titles are matched fuzzily with
   `nucleo`, but only coherently: the matched letters start words or stay in the word they
   started ("chrm" finds "Chrome"), or form one run of three or more letters ("set" finds
   "Reset"). Keywords and subtitles match only by word prefixes, in order, so letters spread
   over a sentence never produce a result.
3. **Query providers** (files) answer each query from an index of their own through
   `Provider::query_items`, which returns a few candidates; the engine ranks them like
   snapshot items and keeps the latest per provider, so their actions still find them.
   **Asynchronous providers** (plugin search providers, AI suggestions) stream results for
   the same `seq`. Stale sequences are dropped on both sides.
4. **Ranking** combines, in order: exact alias, alias prefix, match score, keyword and subtitle
   matches, frecency for this query prefix, then context boosts (BAR-15). Every result carries
   a score breakdown so the UI can explain it (BAR-3).
5. **Stable layout**: sections have a fixed order; late results are inserted only below the
   current selection or within a short settle window (50 ms), so the list never jumps under
   the user's cursor. Results for one query can arrive in several batches (file contents,
   recent files, items providers find per query, plugins): the engine ranks each batch
   afresh and tells the bar (`ResultsChanged`), which places it against what is on screen:
   - While the user has not moved the selection since the query changed, it is
     *automatic* and follows the best result, the first one, as batches arrive, also when
     the first batch had only fallbacks. A fallback is never selected automatically while
     any other result is listed.
   - Once the user moved it (keyboard or pointer, or ran what it opened and came back), it
     stays on the same item. Within the settle window, counted from the query's first
     results, a batch is shown as ranked. After it, results the screen did not show yet
     never appear above the selection: the rows up to it stay put and everything else
     follows it, fallbacks last unless a fallback is selected. Results that only moved or
     changed (a new favorite, an alias) take their ranked places. The next keystroke shows
     the regular order again.
   - The list and the selection change in the same frame, and Enter acts on the row that
     is highlighted on screen, never on a batch still on its way.

   Because the order is fixed, the best result is lifted into a **Top
   Result** section above the others when it scores clearly higher (by a setting margin,
   20 points by default) than the result that would otherwise be first. A weak match in an
   early section, such as an app whose description mentions the query, so never sits on Enter
   above a strong quicklink or file.

Frecency is stored per (query prefix, item) with exponential decay, so typing "te" learns
"Terminal" separately from "Text Editor".

**Context** (BAR-15). Each time the bar opens from hidden, the app reads a `SearchContext`
for the engine (`SearchEngine::set_context`): the frontmost application and, within a 40 ms
budget before the bar takes the focus, whether text is selected (`selected_text` with
`Fallback::Never`; only the yes/no is kept). On a background thread it then reads the front
window's title and tells from it the web site (matched against the browser history the
browsers provider reads, when the front app is a browser) or the git repository (a project
folder name of the developer provider as a whole word of the title), and refreshes the results
(`ResultsChanged`). Nothing asks the browser or the editor, so no permission is needed beyond
the selection's. The context becomes keys, most specific first (`repo:<path>`,
`host:<host>`, `selection`, `app:<id>`); every pick is learned under each key in the store's
`context_usage` table (decayed like frecency). Ranking adds `context` points, `24 · s / (s +
2)` with `s` the decayed picks under the item's strongest key, and names that key in the
breakdown (`contextReason`, "in Firefox"). The empty state lists items picked at least twice
under a key (and not faded below 0.5) in a **Suggested** section after the favorites, titled
by the strongest key ("Suggested in the spellbar repository"). `[bar] context-awareness =
false` stops reading and learning and clears `context_usage`; resetting ranking clears it
too. The browser URL itself is never read: a page the history does not have yet, or a private
window, is not recognised.

**Search history** (BAR-12). Picks with a non-empty query push the query to
`search_history` (newest wins, 500 kept). The bar fetches the newest 100 when it shows and
walks them on ↑/↓ itself. `[bar] search-history = false` stops recording and clears it.

**Quick Keys** (BAR-16). `SearchEngine::quick_key_suggestions` looks at items picked at least
five times (`item_usage`) that have no alias and were not dismissed
(`dismissed_quick_keys`). The typical query is the longest learned prefix at least half of
the picks went through; when it is three or more characters, the first candidate shorter than
it that collides with nothing is suggested: the title's word initials, then its first two and
three letters. A candidate collides with an alias in effect when one starts the other, and
with a scope keyword it equals. Settings › Commands lists the suggestions; accepting saves an
ordinary alias through `commands.toml` with the usual conflict check, dismissing records the
item until ranking is reset.

6. **Fallbacks** (BAR-7) are listed after the results of every query under "Use “…” with"
   and run with the query as their argument. The user chooses and orders them in
   `settings.toml` (`[fallbacks] order` and `disabled`, item IDs): listed items come first,
   in that order; built-in fallbacks the list leaves out follow in their default order; any
   root item whose first argument is text can be listed; disabled ones are left out. The
   built-in fallbacks are Search the Web, then Search Files (its optional text argument is
   the name the screen starts with: a view can open with search text,
   `ViewController::initial_query`). Search Files became a default later, so an order the
   user chose before (a non-empty `order` that does not name it) leaves it out until they add
   it (`Fallbacks::withheld`).

7. **Scopes** (BAR-17) narrow root search to one source. Providers declare them
   (`Provider::scopes`), the engine adds the ones that span providers (Commands, `cmd`), and
   the user's `[scopes]` table in `commands.toml` replaces their keywords or turns them off. A
   query that starts with a keyword and a space (`f invoice`), or a symbol keyword alone
   (`>ls`), is searched in that scope and the response names it, so the bar turns the keyword
   into a chip and keeps only the rest; from then on it searches with the scope's ID. A scope
   either searches some providers or sections, without answers and fallbacks and with the
   thresholds for short and weak matches lifted (one letter finds files), or opens a
   command's view with the rest as its search text (clipboard history `c`, emoji `e`, the run
   dialog `>`). An empty scope lists its recently used items, then its first items. Tab
   enters the scope whose keyword or name the text starts with, or, with nothing typed, goes
   through the scopes; Backspace on an empty query removes the chip and leaves the keyword,
   Escape removes it. Default keywords: `a` applications, `f` files, `c` clipboard, `e` emoji,
   `s` snippets, `q` quicklinks, `b` bookmarks, `os` system settings, `cmd` commands, `>` run,
   `fc` file contents. A scope may set its own placeholder for the search field, in
   sentence case ("Search files…"); without one the bar builds it from the title ("Search
   Files…"), keeping the title's capitals, which may be a proper noun. The built-in scopes
   all set one.
8. **Claimed queries**: a provider may claim a query meant for it alone
   (`Provider::claim_query`), such as one with file search operators (`kind:pdf invoice`).
   Root search then searches only that provider, hands it the whole query, and ranks its items
   against the text it gives back (`invoice`); with no text left, the provider's order stands.

### 4.1 Actions, arguments and views

Running an action returns an outcome: close the bar, copy or paste text, show a HUD message,
show a toast, ask for confirmation (the bar asks, then runs the action again with
`confirmed`), replace the current view's search text (completions, such as Tab in the run
dialog), or open a **view**.

Commands may declare up to three inline **arguments** (text, password or dropdown, BAR-6).
The bar shows them as fields in the search bar, prefilled with the values the command last
ran with; the core checks required values and dropdown choices before the action runs and
remembers the values afterwards (never passwords).

A **view** is a serialisable screen (`spellbar-protocol`): a List (rows in sections, optional
detail pane), a Grid (tiles: text, icon or color), a Detail (Markdown and metadata) or a Form
(input fields, see below). Built-in
commands produce views in Rust; plugins will produce the same types from the plugin host, so
the bar has a single renderer and no command can inject markup. The core's view host keeps
each open view's state behind a `ViewController`, renders it for the current search text and,
for views that ask for it, filters and ranks rows with the root search scorer, so every list
searches the same way. The bar keeps the navigation stack (BAR-10): Escape clears the search
text, then goes back one view (Backspace on an empty search too); ⌘Escape or Shift+Escape
returns to root search, from any field of a form too; closing the bar after an action closes
all views. Leaving the last view searches root again in place, keeping the selected item, so
what the view changed (an alias) shows right away. When the bar was hidden for longer than
the pop-to-root delay (`settings.toml`, 90 s by default) the main process marks the next
`BarShown` as `reset` and the bar starts over at an empty root search; otherwise it opens
where the user left it.

The main process can also open a view on its own and show the bar with it, for work that
starts outside the bar and needs input, such as a typed snippet keyword whose snippet has
arguments. The `BarShown` event then carries the view, which replaces whatever the bar showed;
leaving it returns to an empty root search. `BarShown` can instead carry a root `search`: a
query, or one item shown alone, selected, with its argument values, the field to focus and a
question to ask first. Links, the command line and item hotkeys whose command needs input all
open the bar this way, and the item stays shown (results changing meanwhile do not replace
it) until the user types. A `BarShown` with a view or a search is never marked `reset`: it
replaces what the bar showed anyway. `bar_state` reports the same to a page that loads after
the bar was shown. Native dialogs a command opens (import and export file
pickers) are attached to the bar, which stays open while they are in front.

Most views change only when the user acts on them. A view that follows something going on
without the user, such as a running script's output, keeps the `ViewNotifier` its controller
gets when the view opens and calls it after each change (at most every 100 ms). The view
host then renders it afresh on the next request and the main process sends the bar a
`ViewChanged` event; the bar fetches the view again with `view_search` wherever it is on the
stack, keeps the selected row, and ignores answers older than one it already applied. Root
search has the same in `ResultsChanged`, sent while the bar is visible when results change
on their own (an inline script printed something new): at root, the bar searches again for
the same query and keeps the selected item, unless the user started a search meanwhile.

Markdown in views is rendered without raw HTML, links open in the default browser (web and
mail links only) and only embedded `data:` images load, so a view never makes network
requests on its own.

A **Form** lists text, password, text area (optionally monospace), checkbox, dropdown
(options optionally in sections) and hotkey recorder fields, with read-only descriptions and
separators between them. A hotkey recorder takes the chord the user presses (modifiers show
while held; keys are named by their physical position, so the layout does not change them),
Backspace clears it, and Tab, Escape and ↵ / ⌘↵ keep their meaning in the form; its value is
the chord's canonical text (`Ctrl+Alt+T`), which the view host checks parses. Each input field has a stable ID, a label, an optional placeholder and hint, a default
value and a required flag. The bar owns what the user types: edits are kept per field ID on
the navigation stack, so they survive the command rendering the form again (untouched fields
take the new defaults) and views pushed on top. The form's first action submits it (⌘↵ in any
field, ↵ in a single-line field); its other actions are in the action panel. Every form
action sends the values (text, or a boolean for checkboxes, keyed by field ID) with
`view_action`, and the view host checks them against the form's latest rendering before the
controller runs: one value of the right kind per field, dropdown values among the options,
and for the submit action, required fields filled. The bar checks required fields itself
first, so the round trip only happens for complete forms. A controller rejects input by
answering `Invalid` with a message per field and optionally one for the whole form; the bar
shows them under the fields (linked with `aria-describedby`) and in the footer, keeps the
form open and moves focus to the first invalid field.

## 5. Platform layer

`spellbar-platform` exposes traits; each OS module implements them. Features that need
optional OS permissions request them lazily with a deep link to the right settings page.

| Service | macOS | Windows | Linux X11 | Linux Wayland |
| --- | --- | --- | --- | --- |
| Global hotkey | Carbon hot keys; event tap for double-tap | `RegisterHotKey`; low-level hook for Win-key combos | `XGrabKey` | GlobalShortcuts desktop portal; fallback `spellbar toggle` bound in the compositor |
| Hyper key (BAR-14) | `hidutil` maps the key to F18 while Spellbar runs (restored on exit, also when `SIGTERM`, `SIGINT` or `SIGHUP` ask it to quit; the mappings before it are saved to `hyper-key.json` in the data folder first, and the next start puts them back if a crash left F18 in place); an active event tap swallows F18 and sets ⌃⌥⇧⌘ on other keys while it is held; quick press posts Esc | Low-level keyboard hook swallows the key and `SendInput`s the four modifiers (marked as Spellbar's own); a masking key keeps a lone Win from opening Start | The key's keysyms and modifier mapping are cleared while it is on (restored on exit, signals included, re-applied after other clients change the mapping; the original keysyms, modifier map and auto-repeat are saved to `hyper-key.json` first and kept current, and the next start puts them back while the key still has no keysyms, so a crash or `SIGKILL` leaves no dead key); XRecord watches its presses, XTEST sends the modifiers | Not possible: no protocol lets a client watch or remap keys; the setting says so and suggests a system-level remapper |
| Overlay window | Non-activating panel at status level, all Spaces | Tool window, topmost | Override-redirect | `wlr-layer-shell` where available; GNOME companion extension otherwise |
| Translucency | Native vibrancy | Mica (11) / acrylic (10) | Compositor blur hint | Compositor blur via layer rules |
| Clipboard watch | Change-count polling (250 ms) | Sequence-number polling (250 ms) | XFixes selection events | Through Xwayland for now; `ext-data-control-v1` / `wlr-data-control` next |
| Text expansion | Listen-only event tap; synthetic key events, paste with Command-V | Low-level keyboard and mouse hooks; `SendInput`, paste with Control-V or the terminal's chord | XRecord with the server's XKB keymap and the locale's compose table; XTest, paste with Control-V or the terminal's chord | Not yet: opt-in evdev/uinput helper, or input-method engine |
| Windows | Accessibility API (`AXPosition`, `AXSize`, `AXFullScreen`, `AXMinimized`); `CGWindowListCopyWindowInfo` for the switcher; `NSScreen` visible frames | Win32 (`EnumWindows` with the task switcher's filter, `SetWindowPos` corrected by the DWM frame bounds); `IVirtualDesktopManager` for other desktops | EWMH (`_NET_MOVERESIZE_WINDOW`, `_NET_CLIENT_LIST_STACKING`, `_NET_ACTIVE_WINDOW`); RandR monitors minus struts | Not yet: foreign toplevel protocols + compositor IPC backends |
| Apps | Launch Services + `/Applications` scan | Start menu shortcuts + AppX packages | `.desktop` entries (XDG, Flatpak, Snap) | same |
| Open with an app | `NSWorkspace openURLs:withApplicationAtURL:` (reaches a running instance) | The file type's registered handler (`IAssocHandler::Invoke`) when the app is one; otherwise the shortcut's target with the path or URL as argument; packaged apps activated for the file or the protocol | The entry's `Exec` with the path or URL in place of `%f`/`%u` | same |
| Apps for a file | Launch Services: `NSWorkspace URLsForApplicationsToOpenURL:` (`LSCopyApplicationURLsForURL` before macOS 12) and `URLForApplicationToOpenURL:` for the default; bundles matched to the app list by path | `SHAssocEnumHandlers` for the extension, recommended first, default from `AssocQueryStringW`; matched to Start menu shortcuts by target, handlers without one opened through the handler itself; none for folders | MIME type from shared-mime-info (`globs2`, `magic`, `subclasses`, `aliases`); desktop entries whose `MimeType=` lists it or a parent type, including `NoDisplay` ones; `mimeapps.list` defaults, added and removed associations | same |
| Text insertion | Pasteboard saved item by item, text marked `TransientType`, Command-V, restored after 250 ms | Clipboard saved format by format, text excluded from history and monitors, the application's paste chord, restored after 250 ms | Clipboard saved target by target; a process-wide owner thread serves the text (on PRIMARY too for xterm and urxvt), sees the paste request and then serves the saved targets verbatim | Not yet |
| Selected text | Accessibility API (`AXSelectedText`); Command-C fallback that restores the pasteboard | UI Automation text pattern; copy-chord fallback (Control-C, Control-Insert in consoles) that restores the clipboard | Primary selection, when its owner is the active application | Not yet: primary selection protocol / portal |
| Recent files | `kMDItemLastUsedDate` from the metadata index through `mdfind`, in the home folder; the shared file lists are watched for changes | Shortcuts in the Recent folder, resolved with `IShellLinkW`; their modification time is the last use | `recently-used.xbel` (freedesktop recent files), watched | Same as X11 |
| Move to trash | `NSFileManager trashItemAtURL` | `IFileOperation` with undo (Recycle Bin), no dialogs | freedesktop trash: the home trash, or `.Trash/$uid` / `.Trash-$uid` on other volumes | same |
| System commands | Apple Events to loginwindow, Finder and System Events; `NSWorkspace` | Win32 power, session and shell APIs; registry for dark mode | logind and the desktop session manager over D-Bus, freedesktop trash, UDisks2; dark mode on GNOME and KDE Plasma only | same |
| OS toggles | Volume and mute through `set volume`, hiding apps and the brightness keys through System Events; Wi-Fi with `networksetup`; Bluetooth with `blueutil` when installed; hidden files through Finder's `AppleShowAllFiles`. No Focus or show desktop (no public API) | Volume and mute through the default output's `IAudioEndpointVolume`; Win+D and Win+M; Explorer's `Hidden` setting. No Focus assist, brightness or radios (no desktop API without administrator rights or Windows Runtime capabilities) | `wpctl`, else `pactl`; GNOME `show-banners` for Do Not Disturb and the GTK file chooser's `show-hidden`; `_NET_SHOWING_DESKTOP`; `brightnessctl`, else GNOME's `Power.Screen`; `bluetoothctl`; `nmcli` | same, without show desktop |
| Text recognition (FILE-5, CLIP-3) | Vision (`VNRecognizeTextRequest`, accurate level, language correction) through `VNImageRequestHandler` on the file or the PNG bytes | `Windows.Media.Ocr` with the user's profile languages, on a `SoftwareBitmap` decoded by `BitmapDecoder` | The `tesseract` command when installed, PNG on standard input, the languages chosen from the locale among those installed, one thread, a 60 s limit; Settings explains how to install it when it is missing | same |
| On battery | IOKit power sources (`IOPSGetProvidingPowerSourceType`) | `GetSystemPowerStatus` | `/sys/class/power_supply`: a battery discharging and no mains supply online | same |
| File contents (FILE-6) | Metadata index: `MDQuery` on `kMDItemTextContent` and the display name, run on the calling thread's run loop and stopped on cancel | Windows Search: the `SystemIndex` catalog through OLE DB (`Search.CollatorDSO`), `CONTAINS` with `SCOPE` folders | LocalSearch (Tracker 3) over D-Bus: a SPARQL query with `fts:match`, `fts:snippet` for the matched text, rows read from the endpoint's pipe | same |
| OS automations (SYS-3) | The Shortcuts app's `shortcuts` tool: `list --folders`, `list --show-identifiers`, `run` with input and output files, `view` | Script commands | Script commands | same |
| Script commands (SCRIPT-1) | The file runs itself (shebang) with the executable bit, own process group, login shell `PATH` | By extension (`powershell`, `cmd`, `py`, `node`, Git Bash), `CREATE_NO_WINDOW`, job object | as macOS | same |
| Settings pages (SYS-2) | System Settings panes through `x-apple.systempreferences:` URLs (System Preferences panes before macOS 13) | `ms-settings:` pages; Control Panel items and `.msc` tools through the shell | The desktop's settings app: `gnome-control-center`, `systemsettings`, `cinnamon-settings`, the Xfce dialogs | same |
| Color picker (COLOR-1) | `NSColorSampler` (the system loupe) | The display under the pointer captured with GDI (`BitBlt`); Spellbar's own fullscreen loupe window | The monitor under the pointer captured with `GetImage`; Spellbar's own fullscreen loupe window | Screenshot portal `PickColor`; not available without the portal |
| Notifications (TIMER-1) | `UNUserNotificationCenter` authorization (asked for when a countdown starts); unbundled development builds count as allowed; sent through the notification plugin | Always available (toasts); sent through the notification plugin | An owner of `org.freedesktop.Notifications` on the session bus, or an activatable one; sent by `spellbar-platform` over a kept connection, so failures are reported | same |
| Do Not Disturb (FOCUS-1) | Not available: Focus modes have no public API for apps | Not available: Focus Assist has no public API for apps | GNOME: `org.gnome.desktop.notifications show-banners` through `gsettings`; other desktops have no shared setting | same |
| Contacts (CONTACT-1) | Contacts framework (`CNContactStore`), permission asked on first use; needs `NSContactsUsageDescription` in `Info.plist`, without which the store reports itself unavailable instead of asking | `Windows.ApplicationModel.Contacts` (`ContactManager`); Windows gives the People store only to packaged apps, so unpackaged builds report it unavailable and point to vCard folders | Evolution Data Server over D-Bus (`org.gnome.evolution.dataserver.Sources5` and `AddressBook10`, highest version found), which also holds GNOME online accounts | same |
| Calendars (CAL-1) | EventKit (`EKEventStore`), full access asked on first use (`requestFullAccessToEvents` on macOS 14, the older request before); `NSCalendarsFullAccessUsageDescription` / `NSCalendarsUsageDescription` in `Info.plist` | `Windows.ApplicationModel.Appointments` (`AppointmentManager`), the same packaging limit as contacts | Evolution Data Server (`Calendar8`), occurrences asked for with an `occur-in-time-range?` query, time zones from `GetTimezone` | same |

**Permissions** (`spellbar_platform::permissions`) are one place for the privacy permissions
macOS asks the user for: Accessibility (moving windows, sending keys and pasting, reading the
selection; checked with `CGPreflightPostEventAccess`), Input Monitoring (the keyboard monitor;
`CGPreflightListenEventAccess`), the optional Full Disk Access (file search in protected
folders), and the optional Contacts and Calendars (asked through `CNContactStore` and
`EKEventStore`, whose authorization status they report). macOS has no call that reports Full Disk Access, so Spellbar tries to open the user's
privacy database, which only apps with it can read. `request` shows the system's prompt where
there is one; each permission has its `x-apple.systempreferences:` page. Elsewhere every
permission counts as granted. The module also tells a Wayland session (a non-empty
`WAYLAND_DISPLAY`) from X11, for what onboarding explains.

Settings pages are a maintained table per platform and desktop in `spellbar-platform`
(`settings::table`): title, keywords, a glyph and how to open the page. Page IDs are shared
across platforms (`settings:bluetooth`), so aliases and ranking carry over. Only pages from the
table can be opened, never an arbitrary URL or command line. On Linux the desktop comes from
`XDG_CURRENT_DESKTOP`, and a page is listed only when its program is installed and, where the
desktop has them, its panel or module files are (`gnome-<panel>-panel.desktop`, Plasma 6 KCM
plugins, Cinnamon modules); GNOME pages that moved into the System and Privacy panels in GNOME
46 fall back to their old panels on older versions.

Clipboard monitoring honours the conventions password managers use to mark concealed and
transient content on each platform: the `org.nspasteboard` types on macOS,
`ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory` and
`Clipboard Viewer Ignore` on Windows, and `x-kde-passwordManagerHint` on Linux. Marked copies
are never read. Copies made while an excluded application is in front (password managers by
default) are not read either. Polling on macOS and Windows reads nothing until the change
counter moves, so it costs one cheap system call per interval.

Reading the selected text asks the accessibility layer first and never touches the
clipboard that way. Applications that do not expose their selection (many Electron apps) can
be read with the copy shortcut, but only when the caller allows it, for commands the user runs
on the selection: the clipboard is saved in every format the platform can copy, the copy is
read, and the saved contents are put back. The copy chord is the one of the application in
front (see below), so a terminal never gets a Control-C that would interrupt its program;
terminals without a copy chord are sent nothing. The clipboard watcher treats both changes as
Spellbar's own and does not record them. On X11 the primary selection holds the selection
without any copying; since it outlives focus changes, it is only trusted when its owner is the
client of the active window.

Copied images (CLIP-3) are read after they are recorded, on a worker thread of the clipboard
service: QR codes with `rqrr` (pure Rust, on a greyscale copy), and text with the system's
text recognition when `[clipboard] recognize-text` is on (the default). The results are
stored as extra formats of the clip (`text/plain;recognized`, `text/plain;qr`), encrypted with
the clip's key like its other contents, and kept in memory for searching, so image clips are
found by their text. When the setting is turned on, the 50 newest image clips are read too.
The clip's actions gain Copy Text, Open QR Code Link (for a link) and Copy QR Code Content;
the preview shows the decoded content and the recognized text.

Snippets are inserted by pasting: the clipboard is saved exactly, the text is put on it
with each platform's marker for content that histories should skip, the paste shortcut is
sent, the saved contents are put back and the caret is moved back with the left arrow, one
press per grapheme cluster, for `{cursor}`. When the clipboard cannot be saved nothing is
inserted. macOS and Windows cannot tell when the application has read the clipboard and wait
a fixed delay. On X11 Spellbar owns the clipboard itself: an owner thread answers the target
application's request for the text, so the clipboard is put back as soon as it has pasted,
and afterwards serves the saved targets byte for byte (password-manager markers included)
until another application takes the clipboard; an empty clipboard is given up again. The
clipboard watcher ignores all of these changes: during the insertion, and on X11 by the
timestamps Spellbar took the clipboard with.

The paste and copy chords depend on the application in front. Terminals on Linux and Windows
take Control-V and Control-C as control characters for the program running in them, and
Control-C interrupts it, so one table of known terminals, matched case-insensitively by
`WM_CLASS` on X11 and by executable name on Windows, gives their chords: Control-Shift-V and
Control-Shift-C for most Linux terminals (GNOME Terminal, Konsole, kitty, Alacritty, WezTerm,
foot, Ghostty and others); Control-V and Control-Insert for Windows Terminal and the console
host; Shift-Insert and Control-Insert for mintty. xterm and urxvt paste only with
Shift-Insert, which reads the PRIMARY selection: for them the X11 owner thread offers the text
on PRIMARY as well, saves and restores PRIMARY like the clipboard (or gives it up when its
owner does not answer), and counts the paste request on either selection. macOS terminals
take Command-V and Command-C like every other application. Pasting a clip to the active
application uses the same chords.

Text expansion watches typing system-wide and reports it as text after the keyboard layout,
dead keys and compose sequences, plus resets whenever the caret may have moved (navigation
keys, shortcuts, clicks, another window in front). The paste shortcut (Command-V; Control-V,
Control-Shift-V and Shift-Insert elsewhere, which covers the terminals' chords) is reported as
a reset of its own, so paste sequentially can put the next clip on the clipboard. Keystrokes Spellbar sends itself never come
back as typing: macOS and Windows label them (event source user data, `dwExtraInfo`) and the
monitor skips the label; on X11, where XRecord cannot tell XTest input from real input, the
injector announces each key press it sends and the monitor swallows the matching press within
a short window. Typed text is never logged. Password fields are skipped where the platform can
tell: secure event input on macOS, `ES_PASSWORD` edit controls on Windows; X11 cannot tell,
so per-app exclusions matter there. On macOS the monitor needs Input Monitoring and sending
keys needs Accessibility; both are requested lazily with a deep link to System Settings.

One monitor serves every feature that watches typing (`KeyboardWatch` in `spellbar-builtins`):
the snippet expander and paste sequences. A **paste sequence** starts from a clip in the
history and holds it and every clip copied after it, oldest first. The first goes on the
clipboard at once; each paste shortcut the monitor reports in another application puts the
next one there 300 ms later, after the application has read the clipboard, without moving the
clips in the history. Copying anything else, or the Stop Paste Sequence command, ends it; the
history shows its progress in a row at the top. Pastes made with the mouse cannot be seen.

**Recent files** (FILE-8) merge the operating system's list with Spellbar's own history. The
platform layer reads the list (see the table), drops files that are gone and duplicates, and
sorts by last use. macOS has no public system-wide list: the per-application shared file
lists are undocumented archives that change between releases, so Spellbar asks the metadata
index for files with a recent `kMDItemLastUsedDate`, which Launch Services sets whenever a
file is opened. Spellbar's own history needs no table of its own: every recent file is an item
`recent:<path>`, so opening one from root search is learned like any result, and opening one
from the Recent Files view records the same usage in the store; the view lists those files
even when the operating system did not. In root search recent files appear in the Files
section only for queries of two or more characters that match a name well (providers can
set a minimum score), so they do not crowd out applications and commands. The bar draws the
file manager's icon of each file through the `icon:` scheme: the shell's icon on macOS and
Windows, the MIME type's icon from the icon theme on Linux.

**Window management** (WIN-1) acts on the window that was in front when the bar opened: the
bar notes it each time it appears, before it takes focus, and each command hides the bar,
waits for focus to return and then moves that window. Layouts (halves, thirds and two
thirds, quarters, sixths, maximize, almost maximize, maximize height, center, reasonable
size) are computed in the platform layer from the work area of the display the window is
on (its frame minus docks, task bars and panels), so thirds and sixths follow a portrait
display. A gap between windows and the screen edges comes from `WindowPreferences`, set from
`[window-management] gap` in `settings.toml`. Each placement records the
frame it replaced in an in-memory history of 128 windows; Restore puts that frame back while
the window still has the frame Spellbar gave it (within 32 pixels). Next and Previous Display
move the window to the neighbouring display by position, scaled to keep its relative place
and size. Toggle Full Screen uses the system's full screen on macOS and X11; Windows has no
shared one, so the command is not listed there. macOS needs the Accessibility permission
for every command; without it the HUD says so. Wayland gives applications no way to move
other windows, so the commands report that they are not available there.

**Custom window commands and layouts** (WIN-3, `spellbar_builtins::window::custom`) live in
`window-layouts.toml`, a `ConfigDocument` with `[[commands]]` and `[[layouts]]` lists (and
`[[layouts.slots]]` inside a layout) edited in place through `ListDocument`, so hand-written
comments survive; a `ConfigStore` watches the file and refreshes root search on every change.
An entry with a problem is left out and reported by list and name rather than failing the
file. Geometry is in `spellbar_platform::window::region`: a `Length` is a fraction or pixels,
a `Region` is resolved against a display's work area with the gap (full gap on outer edges,
half on inner ones, so neighbouring regions meet with one gap), and `Region::from_frame`
turns a window's frame back into a region, snapping to the edges and rounding to 0.1 %.
Displays are numbered 1 for the primary, then left to right and top to bottom. A command
places the window that was in front like the built-in layouts (and is undone by Restore). A
layout hides the bar and runs on a worker: it matches each slot to an open window (an app
slot by installed-app identity, name or `WM_CLASS`, narrowed by a title substring; a file
slot by its file name in the title; a URL slot only by its title), opens what is missing
through the host (`launch_app`, `open_path`, `open_url`), polls the window list every 250 ms
for up to 15 s for new windows, places each one on its display (the primary one when the
display is gone) and focuses them in reverse order so the first slot ends on top. File and
URL slots without a title take the front window once the launch settles, which is a
heuristic. Save Window Layout and the editor's Use Current Windows capture the open windows
of the current desktop front-most first, adding a title only when one app has several. Each
command and layout is an item `window-custom:command/<id>` or `window-custom:layout/<id>`,
so aliases, hotkeys and ranking apply as to any command. The settings page draws each
display's work area to scale and edits regions by dragging (5 % steps, 1 % with Shift).

**Menu search** (MENU-1) reads the menus of the front window through
`spellbar_platform::menus`, which returns a flat list of `MenuItem`s (path, enabled, checked,
shortcut, an opaque id) capped at 3000 items and 8 levels and chooses one by id:

| System | Source | Limits |
| --- | --- | --- |
| macOS | Accessibility: the `AXMenuBar` of the app, without the Apple menu; shortcuts from `AXMenuItemCmdChar`/`CmdVirtualKey`/`CmdModifiers` | needs the Accessibility permission; an id is the index path plus the title, checked again before `AXPress` |
| Windows | the window's Win32 menu (`GetMenu`, with `WM_INITMENU`/`WM_INITMENUPOPUP` so dynamic menus fill in), chosen by posting `WM_COMMAND`; otherwise UI Automation menu items and the buttons of tool bars, menu bars and tabs (ribbons), chosen by Invoke, Toggle or Expand | apps that draw their own menus without UI Automation expose nothing |
| Linux (X11) | `com.canonical.dbusmenu`, found from the window's `_KDE_NET_WM_APPMENU_*` properties or the `com.canonical.AppMenu.Registrar`; `AboutToShow` is sent to each top menu so lazy submenus fill in; chosen with an `Event(id, "clicked")` | only apps that export a global menu (Qt/KDE with a global menu, GTK 3 with `appmenu-gtk-module`); GTK's own `org.gtk.Menus` export and Wayland are not supported |

`spellbar_builtins::window::menus::MenuSearch` caches the items per app (by process id, else
app id) for 10 minutes and drops them when choosing an item fails. With menu items in root
search on, each time the bar opens over a window it reads that window's menus in the
background unless they were read in the last 20 s, so root search has them by the time the
user types. Search Menu
Items is a List view that loads in the background with an empty state for each outcome
(loading, no front window, no items, permission missing with a row that asks for it through
the `permissions` module, unsupported with the reason, window closed). Choosing an item hides
the bar, focuses the window, waits briefly and then presses the item; disabled items are not
pressed. With `[window-management] menu-items-in-root` on, the `menu-items` provider answers
root queries of two or more characters from the cache only, never reading menus on the
typing path.

The **window switcher** (WIN-2) lists every normal window, on all desktops, in stacking
order: title, the icon and name of the installed application it belongs to (matched by
bundle identifier, application user model ID or `WM_CLASS` and executable name; otherwise
the executable's icon on macOS and Windows and a generic glyph on Linux), and tags for minimized windows and windows on another desktop
or Space. Enter switches to the window's desktop and focuses it; actions minimize or close
the window or quit its application. On macOS, windows on other Spaces are not in the
Accessibility tree; the window server's list names them only with the Screen Recording
permission, so without it the switcher shows just the windows of the current Space.

**Built-in tools** (M2.5) keep their logic in pure `spellbar-builtins` modules behind a small
host trait, so the desktop app only supplies the selection, clipboard, bar and notifications:

- **Text tools** (TEXT-1): case, line, encoding, hash and time transforms run on the selected
  text, else the clipboard, else text typed as the argument. Transform Text lists every
  transform with a live preview of its result, paste and copy actions, and a statistics row;
  transforms that fail on the input (invalid Base64, not JSON) are marked not applicable.
  Counting, JSON validation, UUID/ULID, password, lorem ipsum and random number generators
  sit beside them. Every transform is also a root command of its own.
- **Timers** (TIMER-1): countdowns from natural durations (`10m`, `1h30`, `90 seconds`,
  `at 9:30`), stopwatches and Pomodoro sessions live in `timers.json` in the data folder
  and survive restarts. A ticker thread finishes due timers with a notification and sound
  (the alert window where no notification can be shown, see below) and keeps the tray title
  and tooltip on the next timer to end. Typing `timer 10m tea` in the bar answers inline with
  the end time.
- **Notes** (NOTE-1, `spellbar_builtins::notes`): every Markdown file (`.md`, `.markdown`)
  in the notes folder is a note, its ID the path relative to the folder with `/`. The folder
  is `[notes] folder`, else `notes/` in the data folder; `spellbar-config`'s folder watcher
  follows edits from other programs (debounced, dot-files skipped) and a rescan reports
  changed and removed IDs to open note windows. Notes deeper than six folders, larger than
  2 MB or past the 5,000th are left out. Titles come from the first line of text, so an
  untitled note (`Untitled.md`) is renamed after its title on its first save, and one still
  untitled and blank when its window closes or opens another note is deleted (unless
  another window shows it or it is pinned); pins live in
  `notes.json` in the data folder and follow renames. Daily notes are `Daily/YYYY-MM-DD.md`.
  Root search matches titles (`[notes] in-root`), the `n` scope and Search Notes match the
  text too; copy as HTML and export render with `pulldown-cmark`. Note windows (`notes.html`,
  labels `notes` and `notes-N`) use a CodeMirror 6 editor that styles Markdown as it is
  typed (headings, emphasis, code, task boxes that tick on click or ⌘↵) and save 600 ms after
  typing stops, on blur and on close; a pinned note's window floats above others.
- **Focus** (FOCUS-1, `spellbar_builtins::focus`): a session has a goal, a planned length
  (pause and extend change when it ends) and optionally a preset. The running session and
  the last 1,000 ended ones are in `focus.json` in the data folder, so a session survives a
  restart. A one-second ticker checks the front window (`spellbar-platform::window`) against
  the preset: apps match by name, ID, `WM_CLASS` instance or executable (a `.desktop` suffix
  ignored), sites by the browser window's host as context awareness finds it (the history
  for the title, else a domain or known site name in the title). Block presets nudge on what
  they list; allow presets on everything else except the system's own apps and allowed
  sites. A blocked app is minimized, asked to quit or only noted (`[focus] blocked-apps`).
  Each time a blocked app or site comes to the front counts as a distraction; while it stays
  in front, the reminder comes again every minute. Nothing is filtered on the
  network: site blocking is a reminder in the focus bar. The focus bar (`focus-bar`, 380 px
  wide, always on top, sized to its content) shows the goal, the time left and pause, +5 min
  and end, and the note about a blocked app with Quit and Allow; with the bar off, nudges
  are HUD messages. Do Not Disturb (see the table) is turned on at the start where the system
  allows it and put back as it was at the end; a completed session sends a notification.
  `focus 45m write` and `focus on write` answer inline in the bar.
- **Color picker** (COLOR-1): a pick goes through the platform's picker (see the table). On
  Windows and X11 the captured pixels reach the loupe window through the `media:` scheme
  (`media:picker/<generation>`, raw RGBA) and the window answers with the chosen point;
  arrow keys move by a pixel (ten with Shift), Enter or a click picks, Escape cancels.
  Picked colors go to `colors.json` (the last 200) and show in the Color History grid.
  Colors copy as HEX, RGB, HSL, OKLCH, SwiftUI or a CSS variable, and typed colors (`#ff8800`,
  `rgb(…)`, `hsl(…)`, `oklch(…)`, `color teal`) are answered inline in the bar with a swatch.
- **Processes** (APP-5): `spellbar-platform::processes` samples processes through `sysinfo`
  (CPU use between two samples, resident memory, executable, command line) and reads
  listening TCP ports from `/proc/net/tcp{,6}` and `/proc/<pid>/fd` on Linux, `lsof` on macOS
  and `netstat -ano` on Windows. The list samples every two seconds on a thread that ends
  when the view closes, and ports every third sample. Processes of installed applications
  are grouped under the application with its icon (macOS: the executable is inside the
  bundle; elsewhere the process or executable name matches the entry's ID, name or
  keywords); a helper process joins its parent's application when both run executables from
  the same folder. Quit sends `SIGTERM` (Windows: `WM_CLOSE` to the process's windows),
  Force Quit `SIGKILL` or `TerminateProcess`, and Force Quit with Child Processes ends the
  descendants deepest first; each asks for confirmation. Spellbar refuses to end itself.
- **Projects and SSH hosts** (DEV-1): Search Projects walks the project folders
  (`[developer] project-roots`, else `~/code`, `~/Projects`, `~/Developer` and other usual
  names, else the home folder) up to five levels deep for folders with a `.git` folder or
  file, skipping hidden folders, dependency and build folders and anything inside a
  repository. Branch and remote come from the repository's files (worktrees through
  `commondir`); `git status --porcelain=v2 --branch` then runs for each repository on the
  same background thread and the list updates as answers arrive. Projects open in the
  editor of the settings, else the first known editor installed, and in the terminal of the
  settings or a known one, with that terminal's own working-directory flag. Search SSH Hosts
  reads `~/.ssh/config` with its `Include` files (globs, `~`, relative to `~/.ssh`), merges
  blocks that name the same host (first value wins, as in `ssh`) and leaves out patterns;
  Connect runs `ssh <alias>` in the terminal (`ssh://` links for Terminal, iTerm and Warp on
  macOS; a console window on Windows without a terminal app).
- **Browsers** (BROWSE-1): profiles are found in each browser's own folders per system
  (Chromium "User Data" folders with `Local State` for Chrome, Edge, Brave, Vivaldi, Arc
  and Chromium, including Flatpak and Snap installs; Firefox's `profiles.ini`; Safari's
  `~/Library/Safari`). Bookmarks come from `Bookmarks` JSON, `places.sqlite` and
  `Bookmarks.plist`; history from `History`, `places.sqlite` and `History.db`. Browsers
  lock their databases, so each read copies the database and its write-ahead log to a
  temporary folder, queries the copy and deletes it. Bookmarks are read at start, after the
  application scan (for the browsers' icons), every five minutes and when Search Bookmarks
  opens; they appear in root search in their own section, each URL once, credited to the
  first browser that has it, and open in the browser they came from. History is read when
  Search Browser History opens; it reaches root search only with
  `[browsers] history-in-root = true` (off by default). Open tabs are listed on macOS only,
  with AppleScript sent to Safari and the Chromium browsers that run (Automation permission,
  asked by macOS; browsers that do not run are never started). Windows and Linux browsers
  offer no local way for other apps to read tabs, so Search Browser Tabs is not offered
  there; a companion browser extension would be needed. Safari needs Full Disk Access; the
  Browsers settings page lists each profile found and why one could not be read.
- **Contacts** (CONTACT-1): the system's address book (see the platform table) and the
  `.vcf` files below `[contacts] folders`, else `~/.contacts` and `~/.local/share/contacts`
  (where vdirsyncer and similar tools keep CardDAV address books, one file per contact).
  vCard 2.1 to 4.0 is parsed with `calcard` (Apache-2.0 or MIT); files are read again only
  when their size or modification time changes. Contacts are read at start, every ten
  minutes, after a settings change and when Search Contacts opens; the system store is
  asked for permission only then or from the settings and onboarding, never in the
  background. A person in several sources shows once (same name and first email address
  or phone number; the system's store wins). Root search matches name, nickname,
  organization, email addresses and phone numbers (also as bare digits) from two
  characters on; Enter opens the contact: its picture (`media:contact/<token>`, the photo
  or initials on a colored circle as SVG), role, note, labeled addresses and numbers as
  `mailto:` and `tel:` links, birthday. Actions write an email, call, copy an address,
  number or the name, and open the contact in the system's app (Contacts on macOS,
  People on Windows, GNOME Contacts or Evolution on Linux) or its vCard file.
- **Calendar** (CAL-1): the system's calendars and the `.ics` files below
  `[calendar] folders`, else `~/.calendars` and `~/.local/share/calendars`. A folder of
  single-event files (a vdirsyncer CalDAV collection) is one calendar, named and colored by
  its `displayname` and `color` files; a file with a calendar name or several events (an
  export) is a calendar of its own. Recurrences (RRULE, RDATE, EXDATE, overridden
  occurrences) are expanded with `calcard` for the days shown, in the event's own time zone
  (IANA, Windows and `VTIMEZONE` names), so occurrences keep their wall-clock time across
  daylight saving changes. Subscription URLs are never fetched. My Schedule shows today
  and the next seven days grouped by day (all-day events first, events spanning days on
  each), a swatch of each calendar's color, the time on the right and the details beside
  the list; events already over today and cancelled ones are left out, and calendars in
  `[calendar] hidden` too. Join Next Meeting picks, among today's events with a video call
  link that have not ended, the one running or starting within ten minutes whose start is
  closest to now, else the next one, and opens its link. Links come from the conference
  fields the source states (`CONFERENCE`, Google's and Microsoft's properties, the online
  meeting link of Windows appointments) and from known services (Zoom, Google Meet,
  Microsoft Teams, Webex, GoTo, Whereby, Jitsi, Skype, Chime, Slack huddles, FaceTime) in the
  URL, location or description, then any web link in the location or URL. The schedule is read
  at start, every five minutes and when a calendar command finds it older than a minute.
  The Contacts & Calendar settings page turns both on and off, edits the folders, hides
  calendars and lists each source with its access status.
- **Dictionary** (DICT-1, BAR-4): Define Word, and answers in root search for “define
  <word>”, “def”, “definition of”, “meaning of” and “<word> meaning” or “definition” (one to
  three words); an answer appears for a known word, or offers the download while there is
  no dictionary. On macOS the system dictionary
  answers first (`DCSCopyTextDefinition` in CoreServices). Elsewhere, and for words the
  system does not know, Spellbar uses Open English WordNet (CC BY 4.0, derived from Princeton
  WordNet 3.0): nothing is bundled; the first lookup without a dictionary offers a one-time
  download of the WNDB release (about 11 MB) from the project's GitHub release over HTTPS
  (`ureq` with rustls and the system's certificate checks, honouring proxy variables). The
  archive must match a SHA-256 fixed in the source; only the index, data and exception
  files are unpacked, into `<data>/dictionary/oewn2024` via a `.partial` folder renamed at
  the end. Lookups binary-search the sorted index files on disk, so memory stays small;
  inflected forms are reduced with WordNet's exception lists and suffix rules, and unknown
  words get spelling suggestions (edit distance two, the word list read once when first
  needed). Every WordNet definition shows its source and licence.

**Notifications** go through one service in the desktop app (`notifications.rs`). The
notification plugin reports success as soon as it queues a notification, even when nothing
will show it, so the service first asks `spellbar_platform::notifications::availability`
(table above). A positive answer is remembered until a send fails; then the platform is
asked again and the send retried once. A negative answer is asked again next time, since a
notification server may start or the user may allow notifications meanwhile. When no
notification can reach the user, the **alert window** (label `alert`) shows it instead: an
always-on-top window in the top right corner of the screen with the mouse that does not take
the keyboard focus, one card per alert (newest first, three visible, more scroll) that stays
until dismissed, with an action where the notice has one (Restart for a timer), Escape
dismissing the newest; the platform's alarm sound plays with it (`canberra-gtk-play`, else
`pw-play` or `paplay` with the freedesktop theme's file, on Linux; `afplay` on macOS; the
system beep on Windows).

### 5.1 File index

File search (FILE-1, FILE-2) runs on `spellbar-index`, an index of the names and paths below
the user's roots that lives in memory and is searched on every keystroke.

**Why not a full-text engine for names.** Searching file names needs substring matches
anywhere in a name ("port" finds "Report.pdf"), updates many times a second while a build
writes files, and has to stay small with a million entries. An inverted index such as
`tantivy` answers word and prefix queries well, but substrings need n-gram fields that grow
several times larger than the names, and every change goes through segment commits and
merges. The names themselves are small enough to scan: Spellbar keeps them folded (lower case,
accents removed) in one buffer and searches it with SIMD substring search (`memchr`), which
takes a few milliseconds for 200,000 names and needs no index beside the names. `tantivy`
serves Spellbar's own content index (FILE-3, below), fed by the same crawler and watcher,
where documents are large and queries are made of words.

**Tree.** Each entry is a 20-byte node (parent, first child, next sibling, name offset,
name length, flags, kind) plus its folded name, and the original name when folding changed
it: about 50 bytes per entry, 45–55 MB for a million files. A path is rebuilt from the
parents only for the results shown. Removed entries stay as tombstones that queries skip;
the tree is compacted when they exceed a quarter of the live entries and before each save.

**Queries.** The query is folded the same way and split into words. Every word must occur in
the name or in one of its folders below the root, and at least one in the name itself, so
"invoice 2024" finds `2024/invoice-march.pdf`. Each word is found once in the whole buffer
and marked in a bit set, so a query costs one scan per word whatever the number of matches.
Matches are scored by how the words hit the name (whole name, name without extension,
prefix, start of a word, anywhere, in a folder), with shorter and shallower paths first, and
only the best few are kept in a bounded heap. A kind filter (folders, documents, images,
audio, video, archives, code) uses the kind stored in each node.

**Operators** (FILE-7). `spellbar_index::operators` parses a query into words and filters, as
a pure function: `kind:` (a kind, or any other value as an extension: `kind:pdf|image`),
`ext:md,txt`, `in:` (a folder name anywhere above the file, or a path, `~` for home),
`modified:` (`today`, `yesterday`, `this-week`, `last-month`, `this-year`, `<7d`, `>2w`,
`2026-01`, `2026-01..2026-03`, `>=2026-03-14`), `size:` (`>10mb`, `<100k`, `1mb..5mb`, powers
of 1024), `"quoted phrases"` (one word with its spaces) and `-` before a word, phrase or
operator to leave it out. Values that do not parse leave the token a word, so `c:` or
`size:big` are still searched for. Times stay relative until the query is built, against the
current time in the system's time zone. Name filters (kind, extension, exclusions, folders)
are checked per node during the scan; a query of filters alone scans every node. Time and
size need the disk: the best 2,000 name matches are looked at with `stat` after the lock is
released, and a query of filters alone lists the newest first. In root search the Files
provider claims a query with operators (section 4), so `invoice kind:pdf` lists only files,
ranked by `invoice`; the files scope (`f`) and Search Files understand the same operators.

**What is indexed.** The roots default to the home folder (plus iCloud Drive on macOS);
the settings window will let the user choose roots and exclusions. Left out, in order of
precedence: hidden files and folders unless they are a root or hidden files are turned on;
nested roots (indexed once, as their own root); the excluded paths (`~/Library` and the
Trash on macOS; `AppData`, its `Local\Temp` and Edge backups on Windows; `.cache`, the
Trash and `snap` on Linux) and names excluded everywhere (`node_modules`,
`bower_components`, `__pycache__`, `$RECYCLE.BIN`, `System Volume Information`); folders
marked as caches with a `CACHEDIR.TAG` (build output such as Cargo's `target`); the user's
own ignore file, which applies to every root and can also bring back what other rules leave
out; `.ignore` files; `.gitignore` and `.git/info/exclude` inside git repositories, the
deepest file winning; and git's global excludes file. The crawl does not follow symbolic
links or cross into other file systems, and stops at a maximum number of entries (2 million
by default), which the status reports.

**Crawl and updates.** A background thread at lowered priority (nice and idle I/O class on
Linux, utility QoS on macOS, background mode on Windows) does all the work, so the bar never
waits for it; queries see the entries crawled so far. Each folder is read on its own and
applied under a short write lock. Every folder keeps a stamp (its modification time mixed
with that of its ignore files), so a later pass reads only the folders that changed. Changes
are followed with `notify`: recursive watches per root on macOS (FSEvents) and Windows, one
inotify watch per folder on Linux. When Linux runs out of inotify watches the index says
so in its status and checks the stamps periodically instead. Events are collected for
300 ms (at most 3 s while they keep coming) and the touched folders are read again. A full
check of the stamps runs every hour, or every 10 minutes when watching is incomplete.

**Snapshot.** The tree is saved to `file-index.bin` in the data folder every 5 minutes when
it changed and when the app quits: a header with a format version and a fingerprint of the
roots, exclusions and ignore file, the nodes and names in little-endian order, and a BLAKE3
hash of everything. It is written to a temporary file and renamed. On start a valid snapshot
with the same fingerprint is searchable at once and then checked folder by folder; any other
file is ignored and the roots are crawled again.

**Search in the bar.** The Files provider answers through `query_items` (section 4) with up
to 24 candidates, only for queries of three or more characters and only for good name
matches, so files rank below applications and commands and short queries stay fast; files
the Recent Files provider already offers are skipped. The Search Files command opens a List
with a kind filter, shows recent files while the query is empty, and offers a detail pane
with the file's metadata and a preview. Previews of text files show the first 32 KB as
Markdown, folders list their first entries, and images are drawn through
`media:file/<token>`: the provider hands out tokens only for files it showed (512 at most),
and the app serves the file behind the token with a restrictive CSP, `nosniff` and a 32 MB
limit, so a view can never ask for an arbitrary path. The actions (open, open with, show in
the file manager, preview, copy the file, path or name, save as quicklink, move to trash
after a confirmation) are shared with Recent Files; moving to trash removes the entry from
the index at once.

**Open With and Save as Quicklink.** "Open With…" (⌘O / Ctrl+O) lists the default
application, the suggested ones for the file's type and every other installed application,
searchable, from `apps::handlers_for` (table above). Handlers the app list does not have
(Linux entries hidden from menus, Windows handlers without a Start menu shortcut) are shown
with their own name and icon. Choosing one opens the file with it, closes the bar and is
recorded in the recent files history with the query typed before. On Linux the MIME type
follows the shared-mime-info recommendation: a single best name match (case-sensitive
patterns first, then weight, then pattern length) wins; otherwise the magic rules decide
between several name matches or stand alone; anything else is `text/plain` when it reads as
UTF-8 text (empty files included) and `application/octet-stream` otherwise. The type's
parents are its `subclasses` entries and `text/plain` for text; the implicit
`application/octet-stream` parent is left out so that hex editors are not suggested for
everything. `mimeapps.list` files are read from `$XDG_CONFIG_HOME`, `$XDG_CONFIG_DIRS` and the
`applications` folders of the data directories, each first as `<desktop>-mimeapps.list`;
the default is the first installed one listed for the type (then its parents) that no file
at least as important removed, else the first associated application. Desktop files are read
again for each request (a few milliseconds) rather than keeping every entry's `MimeType=` in
the search snapshot. "Save as Quicklink" (⌘⇧S / Ctrl+Shift+S) opens the quicklink form with
the file's name and its path, written `~/…` with `/` below the home folder so that the
quicklinks file works on other computers; braces are escaped so they are not read as
placeholders.

**Measured** on a synthetic tree of 212,089 entries in 8,093 folders (Linux, release
build, warm cache; `cargo bench -p spellbar-index`): crawl 0.73 s, 10.7 MB in memory,
9.0 MB snapshot; after a restart searchable from the snapshot in 17 ms and checked in
0.46 s. Query latency (p50): one letter 13 ms (153,000 matches), two letters 6 ms, three or
more letters about 1.5 ms, two or three words 1.9–3.8 ms, no match 0.2 ms.

**Content index** (FILE-3, FILE-5). `spellbar-content` keeps Spellbar's own full-text index
of what is inside the files the file index lists, in `content-index/` of the data folder
(`tantivy`, with a version file; another version is deleted and read again). It reads text,
Markdown and source code (UTF-8, UTF-16 with a byte order mark, else Windows-1252), RTF,
PDF (`pdf-extract`, guarded against panics), Office Open XML (`docx`, `xlsx` with its shared
strings, `pptx`) and OpenDocument files (ZIP and XML, read with `quick-xml`, every part
bounded), and the text in images through the system's text recognition (table above).
Kinds, the largest file (25 MB by default) and folders whose text is not read come from the
settings; at most 1 MiB of text is kept per file, images under 1 KB are skipped, and a file
whose text cannot be read is remembered as failed so it is not read again until it changes.

The index follows the file index: `FileIndex::subscribe` tells it which folders were read
and which files were written after a crawl, a check or a batch of watcher events (or
"everything" after a large change), and the worker compares those files' modification time
and size with what the index holds (fast fields), queues new and changed files newest first
and deletes what is gone. The worker runs on its own thread at lowered priority, commits
every 100 files or 15 s so search sees progress, and with `[files] pause-on-battery` waits
while the computer runs on battery. Its status (phase, files read, waiting, failed, bytes on
disk) is shown in Settings › Files and on the privacy dashboard, where clearing it reads
everything again; turning it off deletes the folder.

Documents hold the path (also as folder ancestors for scoping), the name, the kind, the text
and the modification time and size. The analyzer splits words on non-alphanumeric
characters, drops words over 40 bytes, lower-cases and folds accents. A query matches when
every word starts a word of the text or the name, and phrases occur in order; exact words
rank first (BM25), then prefixes, and matches in the name count double. Snippets ("why this result") are made from
the stored text: the 160-character window with the most distinct query words, cut at word
boundaries with "…", and every match marked as a range, which the bar draws as
`subtitle_ranges` and the detail shows in bold.

**File contents** (FILE-6). Every desktop system also keeps a full-text index of its own, and
reading it costs nothing. `spellbar_platform::content_search` has one `ContentIndex` per
system (the table above), each reporting at run time whether it can answer (the metadata
index is off for a volume, the Windows Search service is stopped, no LocalSearch or Tracker 3
miner is on the session bus). A `ContentQuery` holds plain words, phrases, extensions,
folders (the home folder when none) and a limit; each backend turns it into its own query
language as a pure function (a query string, SQL, or SPARQL with parameters, never with the
user's text spliced in), so query building and result parsing are tested on every system.
Matches carry the path, the modification time and a snippet with highlighted ranges; where
the index gives none (macOS, Windows), `spellbar-builtins` reads the first matching line of
small text files.

Spellbar's content index implements the same trait, and the two work side by side:
`[files] content-index` and `[files] system-content-search` (both on by default) choose which
are asked. `ContentSearch` asks every enabled one on a worker thread, cancelled when the next
keystroke arrives, and merges the matches with Spellbar's own first and each file once, so a
file the system's index also knows keeps the better snippet; the system's index still finds
files outside the indexed folders and kinds Spellbar does not read.

In the bar, `content:` (or `contents:`) is an operator: `budget content:marmalade ext:txt`
looks for files containing "marmalade" whose names contain "budget", and the Files provider
leaves such queries to the contents provider, which claims them. **Search File Contents**
(scope `fc`) lists matches with the snippet as subtitle and detail, the found words
emphasised, and says whether the words were found in the file's text or in the text
recognized in an image. With `[files] contents-in-root` (off by default) root search also
asks after a short pause and adds up to six content matches below the file name matches,
through `ResultsChanged`.

### 5.2 Run dialog

Run Command (RUN-1, `spellbar_builtins::run`) is a List whose first row is the typed line, then
its completions, then the commands that ran before (newest first, searched by substring, 200
kept in `run-history.txt` in the data folder). `>` in root search opens it with the rest of
the query (a scope, section 4). A line that is a link (`scheme://…`, `mailto:`, `tel:`,
`ms-settings:…`, `x-apple.systempreferences:…`) opens with its application; an existing file
or folder (after `~`, `$NAME`, `${NAME}` and, on Windows, `%NAME%`) opens with its default
application unless it is a program; anything else runs in the user's shell (`$SHELL -l -c`,
so the PATH of the login profile applies; `%ComSpec% /D /C` on Windows), detached and
without a window, in the home folder. ⌘↵ runs it in a new window of the terminal the developer
settings choose, with a shell that stays open afterwards (`exec $SHELL`, `cmd /K`,
PowerShell `-NoExit`). The first word completes to programs on the `PATH` (executable files;
`PATHEXT` extensions on Windows, read at most once a minute), and words that look like paths
(`~`, `.`, a separator, a drive) to the entries of their folder, relative to home, hidden ones
only after a dot, with spaces escaped. Tab fills in the completions' common start or the
only one; on a completion or history row it takes that line.

### 5.3 Script commands

Script commands (SCRIPT-1) turn the user's scripts into commands; the header format and the
modes are described for users in [the script commands guide](../guide/script-commands.md).

**Library.** `ScriptLibrary` (`spellbar-builtins::scripts`) reads the `scripts` folder in the
config folder, created on first start with an example script, and the folders listed in
`scripts.toml` (section 8.1). Only the files directly in a folder are read, hidden files
skipped, at most 2,000 per folder, and of each file the first 16 KB: a file with a NUL byte
or without an `@spellbar.` key in a comment among its first 64 lines is not a script. Each
script keeps its parsed header, its problems (errors keep it from running, warnings drop a
setting) and whether it is executable. One `notify` watcher follows the folders
(non-recursively) and `scripts.toml` through `UserFile`; changes settle for 250 ms before the
folders are read again. Every script is an item `scripts:<path>` in the Commands section,
with its arguments as inline arguments, so ranking, aliases and remembered values work as
for built-in commands. Scripts with errors stay in search with an *Error* tag and open their
problems.

**Running.** `spellbar-platform::script` starts a script: on macOS and Linux the file itself
(the kernel reads the shebang), only with the executable bit, in a process group of its own,
with the login shell's `PATH` (resolved once in the background with `$SHELL -l -i -c`,
falling back to `-l -c` and to common folders, at most 5 s) merged before Spellbar's own; on
Windows the program its extension calls for, without a console window (`CREATE_NO_WINDOW`)
and inside a job object. Stopping sends `SIGTERM` to the group, then `SIGKILL` after 2 s, or
ends the job. A `ScriptRun` reads both pipes on threads of their own, decodes UTF-8 across
chunk boundaries, strips terminal escape sequences with a small state machine, keeps up to
2 MB, and notes the first and last lines of each stream for summaries. After the script
exits, it reads for another 300 ms at most, so a program left running in the background
cannot hold the run open.

**Modes.** *full* pushes an `OutputView`, a Detail view whose Markdown is a code block of the
last 2,000 lines, fenced so that no output can close it, updated through `ViewNotifier`;
closing the view stops the script. *compact* and *silent* close the bar and report through
the app's `ScriptHost` (the HUD) when the run ends. *inline* scripts run on a scheduler
thread: once when loaded or changed and when the user runs them, and every `refreshTime`
(at least 10 s) when set, 10 s at most per run. A failure doubles the wait (up to an hour)
and five in a row pause refreshing until the user runs the script or the file changes. New
subtitles rebuild the items and send `ResultsChanged` (section 4.1).

**Adapters.** The modes *list*, *dmenu* and *jsonrpc* (EXT-9, extensions spec section 8)
open an `AdapterListView` or an `RpcView` (`scripts::adapters`) instead of the output. List
and dmenu scripts run through `ScriptRun` like the others, with `SPELLBAR_ADAPTER` set and,
for a chosen row, a second run with the choice in the environment, as the last argument and
(dmenu) on standard input; the platform's `Launch` gained a piped stdin for that. A script
that filters itself (`@spellbar.filter script`) is started again for each query and the run
for the previous query stopped. A JSON-RPC script is one process per open view: a reader
thread matches answers to requests by ID and turns `refresh` notifications into a view
update; a waiter thread notes how it ended; dropping the last view that uses it sends
`shutdown`, closes stdin and stops it after 1 s (killed 2 s later). Their rows are ordinary
list items of the view protocol, with Copy, Paste, Open and Reveal carried out by Spellbar
and `run` actions handed back to the script.

**Safety.** Scripts run only on an explicit action, apart from the inline scripts the user
put in their folders. `needsConfirmation` answers the first run with a confirmation; a
script without the executable bit asks to be made executable (`chmod +x`, limited to who
may read it) before it runs. Icons are local only: an `icon:image/<path>` URL serves an
image file decoded and encoded again as PNG, so only a picture can come back. Editing a
script opens it in the text editor (`open -t`, the `edit` verb, `xdg-open`), never with
its default application, which would run it.

### 5.4 Automations

OS automations (SYS-3) are what the user already automated outside Spellbar. On macOS these are
the Shortcuts app's shortcuts: `spellbar_platform::shortcuts` lists them with their folders and
identifiers and runs one with text input through the `shortcuts` tool, and each one is a
command in root search (`shortcuts:<identifier>`, `[automations] shortcuts-in-root`) with an
optional **Input** argument. Its actions run it with the typed input, the clipboard's text or
the selected text; one short line of output goes to the HUD, anything longer opens in the bar
with Copy and Paste, and a third action copies it straight away. The tool cannot tell whether
a shortcut takes input, so the argument is optional for all of them. Windows and Linux have no
automation app that other programs can list and run with input, so script commands (section
5.3) fill the role there. The **Automations** command lists the shortcuts by folder and the
script commands on every system and runs either, asking for arguments in a form; the
settings page for scripts is called Scripts & Automations.

### 5.5 Workflows

Workflows (FLOW-1) chain a trigger through steps to actions; users read about them in
[the workflows guide](../guide/workflows.md), and `schemas/workflow.v1.json` documents the
file.

**Files.** Each workflow is `<id>.toml` in the `workflows` folder of the config folder.
`spellbar-flows::Library` reads every file in it (at most 1,000, 1 MB each), follows the
folder with `spellbar-config`'s folder watcher and keeps for each file its `WorkflowSpec` (the file as
written, flat serde types shared with the settings window through tauri-specta), its
problems and, when it has no errors, a checked `Plan`. A file that does not parse is listed
with the parser's message and runs nothing. The editor saves through `toml_edit`'s
serializer, so a saved file reads like a hand-written one; the File view saves the text as
typed.

**Checks.** `compile` turns a spec into a plan: it parses every template (`{{name | filter}}`)
and refuses unknown variables and references to `steps.<id>` of the same or a later step;
compiles regular expressions (with `i`, `m`, `s`, `x` flags), file globs, JSON paths
(`$.a[0]`, `[*]`, `["key"]`, negative indexes), durations, times, weekdays, five-field cron
expressions (names, ranges, steps, day-of-month or day-of-week as cron does) and hotkeys
(`spellbar-protocol`'s `Hotkey`, with `mod` read as Command on macOS and Control elsewhere).
Problems name the trigger or step they concern; warnings drop only the bad setting.

**Engine.** `spellbar_flows::run` runs a plan on the calling thread against a `Host` (the app)
and an `Observer` (the run view or the editor's test run). Each step renders its templates
from the variables (`input`, `output`, `steps.<id>`, `arguments.<name>` and `arguments.<n>`,
`trigger.*`, `workflow.*`, `clipboard`, `date`, `time`, `now`), runs, and passes its output
on; action steps pass their input on. `when` skips a step, a `condition` step stops the run
(status *stopped*) or fails it, `continue-on-error` carries on with an empty output. Each run
has a time limit (`timeout`, five minutes by default) and each step one of its own; a
`Cancel` token is checked between steps and while a script, command or AI call runs. Text
transforms, regular expressions, JSON paths, filters and templates run in Rust, without a
shell. The run ends with a `RunRecord`: trigger, status, duration, error and per step its
status, duration, output length and target (the command, script, file or link), never the
text.

**In the app.** `spellbar-builtins::workflows::Workflows` connects plans to the app through
the `WorkflowApp` trait (the AI runtime, the clipboard, paste, notifications, the HUD, the
bar). Command steps call `SearchEngine::perform` with the command's ID, so extension commands
go through their plugin's capability checks like any other run; a step that opens a view
reads it until it has loaded, then closes it. Script steps start the file, or a shell line
written to a private temporary file (`sh` on macOS and Linux, `cmd` on Windows), with the
input on stdin and `SPELLBAR_WORKFLOW=1`. AI steps go through the AI runtime with the
`commands` feature, so the provider chosen for AI commands answers.

Triggers: a workflow with a keyword is an item `workflows:<id>` in root search, with the
keyword's arguments as inline arguments; hotkeys join the item hotkeys (`customize::Hotkeys`,
the commands file wins a chord both want) and run the workflow with `trigger.type =
hotkey`; a scheduler thread keeps the next time of every schedule and sleeps until the
earliest (at most a minute, so clock changes are noticed); file triggers each get a `notify`
watcher whose events settle for 500 ms per file; clipboard triggers hear copies through
`ClipboardService::on_copy`, after its privacy filter (passwords, excluded apps), either from
clipboard history's watcher or, while history is off, from a watcher that records nothing.
Text a workflow copied does not fire clipboard triggers again. A run that shows something in
the bar follows the run in a `RunView`; other runs happen in the background and report
failures in the HUD. Every run goes into `workflow-runs.jsonl` in the data folder (the 500
newest kept) and its command, script, AI, file, clipboard and open steps into the audit log
under `workflow:<id>` (section 7), where the privacy dashboard shows them.

**Editor.** Settings › Workflows lists the workflows (problems, last run, on/off) and edits
one: triggers, steps (added, reordered, retyped, configured per type), the File view, live
checks (`workflows_check`) and test runs. `workflows_test` runs what the editor holds,
saved or not, and streams `WorkflowTestEvent`s (step started, step finished with up to
20,000 characters of output, effects, the end); copy, paste, notify, open and show are
reported without being carried out unless the user allows them. Test runs are marked as
such in the history.

## 6. Plugin runtime

Summarised here; the contract is in [extensions.md](extensions.md).

- A plugin is a folder with `spellbar.json` and one ES module per command in `dist/`, built by
  `@spellbar/cli` (`spellbar-plugin build`, esbuild). The `spellbar-plugin` crate reads and checks
  the manifest (`Manifest::parse`): first its shape, stopping at the first problem, then every
  rule the shape cannot express, each problem with the path of the value
  (`commands[1].mode: unknown variant …`). `schemas/plugin-manifest.v1.json` describes the
  same shape for editors and is tested against the same cases.
- `@spellbar/api` (`packages/api`) ships a React reconciler. Plugin components render into a
  serialisable tree (List, Grid, Detail, Form, ActionPanel...) that the host sends to the app
  whole after every commit; the app checks it and turns it into the same view protocol
  built-in commands use, which the bar renders with Spellbar's own components. Plugins
  therefore look native, inherit themes and accessibility, and can't inject arbitrary HTML
  into the bar (section 6.4).
- Custom-drawn widgets render in a sandboxed iframe on a separate origin with a strict CSP and
  a `postMessage` bridge to the same broker (section 6.6).
- Background commands, tray menus and widgets refresh on intervals scheduled by the main
  process, so a plugin uses no CPU between runs (section 6.5).

### 6.1 The plugin host

`spellbar-plugin-host` is a separate executable, shipped next to the app's own (a Tauri
sidecar; `SPELLBAR_PLUGIN_HOST` points elsewhere for development). It embeds QuickJS-ng through
`rquickjs` and has no I/O of its own: it reads its standard input and writes its standard
output, and plugin code reaches nothing else.

- **The SDK is preloaded, not bundled.** Each plugin context evaluates a small prelude
  (console, timers, `queueMicrotask`, the call bridge) and then one bundle of `@spellbar/api`
  with React and the reconciler (`js/sdk.gen.js`, built by `packages/api/scripts/
  build-runtime.mjs` and checked to be current by its tests). The modules `@spellbar/api`,
  `react` and `react/jsx-runtime` are tiny shims over that bundle, so plugins mark the three
  as external when they bundle: one React per plugin runtime, a few KB per command, and an
  SDK fix reaches every plugin with the app. The bundle also provides `fetch`, `Headers`,
  `Response`, `URL`, `URLSearchParams`, `TextEncoder`/`TextDecoder` and base64.
- **Event loop.** Each plugin thread runs jobs (run, action, release, API replies) and its
  timers, which the prelude asks for through the host so that `setTimeout` and intervals fire
  between calls too. After each call the thread settles: it drains promise jobs and fires due
  timers (at most 200 in a row) until nothing is left that could finish without the app. A
  call whose promise cannot settle any more (no timers, no host call in flight) fails as
  "never settles" instead of waiting for the timeout.

- **Isolation.** Every plugin gets its own thread with its own QuickJS runtime and context,
  created on its first command, so plugins share no JavaScript state and one plugin's limits
  never touch another's. Modules load only through a resolver that knows one module,
  `@spellbar/api`; any other import fails. A command's module is evaluated once per source
  text (a changed file is evaluated again under a new name), and its default export is
  called with `{ command, arguments }` for each run.
- **Limits** (per runtime, sent by the app with each run): heap 64 MB, JavaScript stack
  1 MB (at most 8 MB, on a 16 MB thread), a CPU slice of 200 ms and a timeout of 10 s per
  call. QuickJS's interrupt handler stops a script that ran for longer than the slice
  without waiting for the app, or past the timeout; the interrupt cannot be caught by the
  script. Time spent waiting for a host API answer does not count against the slice but
  does against the timeout. The runtime's allocator keeps the heap limit and notes when it
  refused memory, so running out is reported as `outOfMemory` however QuickJS surfaces it
  (an `InternalError`, or a thrown `null` when not even that fits). A runtime that ran out
  of memory is dropped and the next run starts a fresh one; the host itself keeps running.
- **Host APIs** are native functions in each context. Synchronous ones (rendering a pushed
  view, `navigation.pop`, `form.reject`) block for the `apiReply`; the others send the call
  and resolve their promise when the reply arrives as a job, so a plugin keeps running timers
  and other work meanwhile.
  Errors carry a `code`: `PermissionDenied`, `InvalidArgument`, `Unsupported` or `Failed`.
  `console` goes to the app's log as `log` messages.
- **Views.** A `view` or `tray` command mounts its component in a new view root; the first
  commit's tree is the run's result. Every later commit (state, `usePromise` resolving, a
  timer) goes to the app as `update` with the whole tree. Function props become stable
  handler numbers per element and prop, which the app sends back with `action` and its
  arguments (search text, dropdown value, form values). Roots stay mounted until the app
  sends `release` (the view closed).

### 6.2 Host protocol

Both directions carry frames: a 4-byte big-endian length, then that many bytes of UTF-8
JSON, one message each, at most 16 MiB. Messages are objects tagged by `type`
(`spellbar_plugin::ipc`). The first frame each way is `hello` with the protocol version (4); a
host that answers with another version is stopped.

| App → host | Fields | Answer |
| --- | --- | --- |
| `hello` | `protocol` | `hello` with `protocol` and `version` |
| `run` | `call`, `plugin`, `command`, `mode`, `source`, `limits`, `launch` | `result` |
| `action` | `call`, `plugin`, `view`, `handler`, `args` (left out when empty) | `result` |
| `release` | `plugin`, `view` | none |
| `unload` | `plugin` (drops its runtime) | none |
| `apiReply` | `call` (the host's number), `result` (`{"Ok": value}` or `{"Err": {code, message}}`) | none |
| `shutdown` | | the host exits |

| Host → app | Fields |
| --- | --- |
| `result` | `call`, `outcome`: `done`, `view` (`view`, `content`) or `failed` (`error`: `kind`, `message`) |
| `api` | `call`, `plugin`, `method`, `params` |
| `update` | `plugin`, `view`, `content` (the view's tree after a commit of its own) |
| `log` | `plugin`, `level`, `message` |

Failure kinds are `exception`, `interrupted` (CPU slice), `timedOut`, `outOfMemory`,
`stackOverflow`, `invalidModule` (no default export, or no view from a view command) and
`unknown` (a view or handler that is gone). Calls are numbered by their sender and may be
answered in any order; nothing the host sends is trusted.

### 6.3 Supervision

`PluginHost` (`spellbar_plugin::supervisor`) is the app's side. It starts the host on the first
command, so plugins cost nothing until used, and answers each `api` message on a thread of
its own.

- When the host exits, every call in flight fails ("the plugin host stopped unexpectedly")
  and counts as a crash against its plugin. The next call starts a new host after a delay
  that doubles with each crash in a row, from 250 ms to 30 s, and starts over once a host ran
  for a minute; a call never waits more than 2 s for a restart and fails with "restarting"
  instead.
- A call not answered within its timeout plus 2 s means the host is stuck in native code: it
  is killed, and the crash counts against that call's plugin alone.
- A plugin with 3 crashes within 10 minutes is disabled: its commands show the reason
  ("Disabled after stopping the plugin host 3 times in 10 minutes") and refuse to run until
  it is enabled again.
- Every failure ends in the bar as a failure toast naming the plugin; the bar never waits
  longer than the call's timeout.

In the app, `spellbar_builtins::plugins` loads the plugins of the development folders in
`settings.toml` (section 8.1), lists their `view`, `no-view` and `background` commands in
root search (Commands section, IDs `plugins:<plugin ID>/<command>`) with their arguments,
and lists a folder that cannot load as an item whose action shows every problem. A
`no-view` command's HUD, toast, `closeBar`, paste or `launchCommand` becomes the outcome of
its run (closing the bar by default); a `view` command's tree is checked (section 6.4) and
pushed onto the bar, and its actions run in the plugin. Reload Plugins reads the folders
again; runtimes and views start over.

**Hot reload.** A development session (section 3.1) reloads only the plugins in its folder:
their runtimes in the host are unloaded, the folder is read again (a plugin disabled after
crashes is enabled again), and their schedules, tray menus and root search items are
rebuilt. Open views are tracked as `LiveView`s: the view the command opened with its launch
arguments is run again in the new runtime and rebound to the same bar view, whose notifier
makes the bar render it in place.
Views that cannot be rebuilt (pushed by an action, or of a plugin that no longer loads) are
closed through the `views-closed` event: the bar pops back below the first of them and shows
a toast, “Reloaded <plugin>” or the first problem. The session's log listener receives the
plugin's `console` output and every failure message, which `spellbar-plugin dev` maps back to
`src/` through the bundle's source maps.

A command whose required preferences have no value opens a form for them first
(`OnboardingForm`); saving it runs the command, whose view takes the form's place. Values are
kept per plugin and command in `plugin-preferences.json` in the data folder; `password`
values go to the OS credential store (`spellbar_platform::secrets`), or where there is none
(a Linux session without a secret service) to the encrypted secrets file (see Secrets in
section 8). A `plugin-secrets.json` of earlier versions, which kept them in plain text, is
moved there at startup and deleted. `LocalStorage` (5 MB per plugin, refused beyond) and `Cache` (10 MB, oldest entries
evicted) are JSON files per plugin in the data and cache folders.

### 6.4 Views from plugins

A tree node is `{ type, props, children }`; element-valued props of a component
(`actions`, `detail`, `metadata`, `searchBarAccessory`) arrive as `slot` children named after
the prop. `spellbar_builtins::plugins::view` turns `list`, `grid`, `detail` and `form` trees
into the view protocol's List (sections, rows with accessories and detail pane, empty view,
search bar dropdown), Grid, Detail (Markdown and metadata) and Form (every field kind), with
the same limits as before: at most 2000 rows, 30 actions per row, 100 sections, 200 form
fields, and errors that name the place (`list > list-section[0] > list-item[2].title`).
Unknown element types are errors; unknown props are ignored, so a newer SDK can add some.

Actions are `custom` (a handler), `submit` (the handler gets the form's values), `push` (a
handler that renders another view: the SDK mounts it in a new root and the app opens it
above the current one) and the presets `copy`, `paste`, `openUrl`, `open` and `reveal`. The
presets run in the app; copy, paste and web links need no capability because the user picks
them, while opening or revealing a path is checked as `fs.read`. A List without
`onSearchTextChange` is filtered by the bar; with it, each query goes to the plugin
(`render` calls the handler) and the list is shown as the plugin renders it. A dropdown's
`onChange` gets the picked value. A view the plugin renders again on its own (data loaded,
a timer) reaches the bar through the view's notifier, like a running script's output.

`SubmitForm`'s handler may answer `{ errors, message }`; the SDK sends it as `form.reject`
and the form stays open with the messages under their fields.

Pickers are `date-picker` (`type` `date` or `dateTime`, `defaultValue` as local time text),
`tag-picker` (`dropdown-item` children, `defaultValue` a list of values) and `file-picker`
(`allowMultipleSelection`, `canChooseDirectories`, `defaultValue` a list of paths). Their
values are `FormValue::Text` for dates and `FormValue::List` for tags and paths;
`spellbar_core::form` checks that dates exist, that tags are options and appear once, and that
paths are absolute without `..`. The bar draws a date input, chips with a menu, and a button
that calls `pick_files`, which opens tauri-plugin-dialog's file dialog while the bar is held
open.

A list or grid with an `onLoadMore` handler gets `pagination: { hasMore }` in the protocol.
The bar calls `view_load_more` near the end (scrolling, or the selection within five rows of
it); `ViewHost::load_more` runs the controller's `load_more` (the plugin's handler, or the
clipboard history's next 100 clips) and renders the view again for its query. The bar also
reports the selected row with `view_select`, throttled to one call per 100 ms with the latest
row last; `ViewHost::select` drops repeats and calls the controller's `set_selection`, which
runs `onSelectionChange` for plugins. Built-in views can use both through `ViewController`.

A toast a plugin changes after its action returned goes to `ViewNotifier::toast` of the
plugin's newest open view; the desktop app emits `ViewToast` to the bar when the bar is
visible and the view is still open (the bar shows it if the view is on its stack), and
otherwise answers `false` so the plugin shows a HUD.

### 6.5 Background and tray commands

The app keeps a timetable (`plugins::scheduler`) of `background` commands with an
`interval` and of every `tray` command. Intervals are at least a minute; each run moves by a
stable jitter of up to 10 % (at most 30 s) so plugins do not wake together, and a command
first runs within 10 s of loading. A reload keeps when commands that stay are due. A thread
sleeps until the next run; scheduled runs have no UI: they may not ask for permissions (an
unapproved capability is refused), their toasts are dropped, and what they report with
`updateCommandMetadata` becomes the command's subtitle in root search. Running a background
command from root search runs it at once as the user.

A tray command renders `<Tray>` (title, tooltip, items, sections, submenus, separators); the
view stays mounted and each update changes the menu. The desktop app shows one tray icon per
tray command (the plugin's icon, the title beside it where the platform draws titles: the
macOS menu bar and some Linux indicators; the tooltip on Windows and macOS) with the menu,
and runs an item's handler in the plugin; HUD and toasts it asks for go to the HUD. Menus are
all a tray command shows: no views or arbitrary content open from the icon. On Linux the
icons need an indicator host (a desktop with StatusNotifier and D-Bus).

### 6.6 Widgets

`spellbar-builtins::widgets` owns the layout (`widgets.toml`, section 8.1), the catalogue of
built-in and plugin widgets and one render thread. A placement renders when it is placed,
resized, on its interval (at least a minute), when the bar shows a row widget older than
10 s, or when it is due after an action; the render
thread keeps the last result per placement and the app sends `WidgetsChanged` with the new
contents. Built-in widgets render in Rust; template widgets render through the plugin host
(`RunMode::Widget`, protocol v3): the module's default export gets the placement's size and
preferences and returns a template tree the app checks like a view. Actions on widgets and
list items run in the plugin as a command's actions do; a pushed view opens in the bar.

The bar's empty state shows the row above the results. Desktop widgets are one borderless,
transparent, undecorated window each (`widget-<id>`), the dock one more (`dock`); the desktop
app creates and closes them when the layout changes. Moving one is debounced, snapped to a
16 px grid and saved under a key of the current display arrangement
(`<width>x<height>+<x>+<y>` of every display), so each arrangement keeps its own positions.
Below-other-windows is per platform: the macOS desktop window level on every Space
(`spellbar-platform::desktop_window`), the bottom of the z-order on Windows, keep-below and
skip-taskbar on X11; Wayland has no way for an app to do either, so there they are normal
windows. Locked widgets ignore pointer events.

Canvas widgets are pages from the plugin folder served by the `widget-canvas:` URI scheme
(`http://widget-canvas.localhost` on Windows) as
`widget-canvas://<instance>/<path>`. The handler resolves paths under the plugin's
folder only (no `..`, canonicalised, at most 8 MB), answers with a strict CSP, `nosniff`,
`no-referrer`, `no-store` and a `Permissions-Policy`, and injects the bridge script into HTML
pages. The iframe is `sandbox="allow-scripts"`, so its origin is opaque. The bridge posts
calls to the parent frame, which checks the sender and forwards them to `canvas_call`; that
allows a fixed list of methods (storage, preferences, environment, `fetch`, `open`), each
through the capability broker with the plugin's identity. The frame watches the page with a
ping every 2 s and stops it when it stops answering, floods the bridge or grows past 64 MB of
heap where the engine reports it.

## 7. Capability broker

Every privileged request from a plugin or the AI runtime goes through `spellbar-broker`:

1. Look up what the caller's manifest declares and what the user approved for it.
2. Match the request: a `network` host against host patterns (`*.example.org` matches
   subdomains only, a pattern with a port only that port), an `fs.read` / `fs.write` path
   against globs (`~` expanded, `*` within a folder, `**` across, paths with `..` refused),
   a `shell` program by name with its arguments joined by spaces matching the whole pattern,
   the switches (`selection`, `apps`, …) as they are.
3. Allow only when the declaration **and** the approval cover the request and the user did
   not revoke the capability; otherwise deny with the reason (not declared, not approved,
   revoked), which the plugin sees as `PermissionDenied`.
4. A capability that is declared but not yet decided is asked about the first time a command
   the user started uses it: the bar shows "Allow “Issues” to connect to api.example.com?"
   with Don't Allow, Always Allow and Allow Once (the default). Always approves what the
   manifest declares under that key; Don't Allow revokes it until the user changes it in
   Settings › Extensions; Allow Once and a dismissed question decide nothing. One question is
   asked at a time; background runs are refused instead of asking.
5. Append an entry to the audit log that powers the privacy dashboard (EXT-11). `check`
   is `decide` and `record`; a web request decides first and records after it was carried
   out, with its method, status and the size of the answer (or why it failed).

**Approvals** live in `plugins.lock` in the config folder (extensions spec, section 7.3),
beside the installs the store recorded: per plugin the approved capabilities, revoked keys, how
they were approved and when. Writes go to a temporary file that is synced and renamed; a
damaged file is moved aside and approvals are asked for again. An older `plugin-grants.json`
in the data folder is carried over once and renamed `.migrated`.
Development plugins are not approved when they load: they ask on first use like any other.
Settings › Extensions shows each declared capability as Allow, Ask or Don't Allow
(`approve_key`, `unapprove_key`, `revoke`). `Broker::unapproved` lists what an update adds
beyond the approval (narrowing never asks).

**The audit log** is `plugin-audit.log` in the data folder: one JSON line per decision with
the time, plugin, capability, what was reached (host, path, program, `read`/`write`; never
contents), the decision and the reason, and for web requests `method`, `status`, `bytes` (of
the answer) or `error`; bodies are never logged. It rotates at 1 MB, keeping three older
files (`plugin-audit.log.1` newest). A line cut short by a crash is skipped when read and
ended before the next entry.

Allowed repeats are coalesced, so a widget that polls every few seconds cannot push the
interesting entries out of the log: an allowed entry identical to one written less than an
hour before it (`AuditLog::COALESCE_MS`; same plugin, capability, target, method, status,
size and error) raises that entry's `count` and sets its `lastTime` instead of taking a line.
An allowed entry's line is written with trailing spaces that leave room for both fields, and
the line is rewritten in place at the same length; nothing else is ever edited, and denials
are never coalesced. Runs live in memory for the current file only: after a restart or a
rotation, the next repeat starts a new entry. Queries with `since` read up to an hour
further back and keep entries whose `lastTime` reaches the period; last uses count the
`lastTime`.

The privacy dashboard reads it without loading it whole: `AuditLog::query` walks the files
newest first and each file backwards in 64 KiB chunks, stops once it has a page or passes
the filter's `since`, and pages on with `before` (the time of the last entry shown).
`AuditLog::last_uses` builds an index of the last use (and last allowed use) per plugin and
capability on first request by reading every file once, then keeps it up to date on append.
`export` writes the entries a filter accepts as a JSON array, oldest first. The dashboard's
other numbers come from `Plugins::privacy` (grants, declared capabilities, storage and cache
sizes on disk, the timetable and the last run of each scheduled command, kept in memory
since the app started) and `Store::data_usage` (rows and bytes of clipboard history, ranking,
search history and remembered arguments).

## 8. Data and configuration

| Data | Where | Format |
| --- | --- | --- |
| Settings, hotkeys, aliases, quicklinks, snippets, workflows, installed plugin list | config folder | TOML, hot reloaded; `settings.toml` takes per-system `[os.<macos\|windows\|linux>.<table>]` and per-computer `[machine.<name>.<table>]` overrides (section 8.1) |
| Installed packs and the items each owns | config folder, `packs.toml` | TOML (section 8.3) |
| Where the config folder is, git sync and backup choices of this computer | data folder, `sync.json` | JSON |
| Backups of the config folder | data folder, `backups/<time>-<reason>.zip` | zip with `spellbar-archive.json` (section 8.3) |
| Spellbar's MCP server token | data folder, `mcp-token` | text, readable only by the user; one left in the config folder by an earlier version is moved |
| Notes | notes folder (`[notes] folder`, else the data folder's `notes/`); pins in the data folder, `notes.json` | Markdown files; JSON |
| Focus sessions and history | data folder, `focus.json` | JSON |
| Frecency, history, clipboard | data folder | SQLite |
| Timers, picked colors | data folder, `timers.json`, `colors.json` | JSON |
| File index | data folder, `file-index.bin` | own binary snapshot, checked with BLAKE3 |
| Content index | data folder, `content-index/` | `tantivy` index, not encrypted (it holds the text of files that are themselves on disk unencrypted); deleted when turned off |
| Clipboard content | data folder | encrypted (XChaCha20-Poly1305) with a key in the OS credential store; where there is none, in a key file only the user can read |
| Plugin storage and cache | data folder `plugin-storage/`, cache folder `plugin-cache/`, per plugin | JSON |
| Plugin preferences | data folder, `plugin-preferences.json` | JSON; passwords in the OS credential store |
| Installed plugins, added marketplaces, plugin approvals | config folder, `plugins.lock` | TOML (extensions spec, section 7.3) |
| Installed plugins' files | data folder, `plugins/<id>/` | built packages, unpacked |
| Store cache: catalogues, git clones, packages, icons | cache folder, `store/` | JSON, bare git repositories, `.spellbar` zips |
| Plugin audit log | data folder, `plugin-audit.log` | JSON lines (section 7); also workflow steps, under `workflow:<id>` |
| Workflows | config folder, `workflows/<id>.toml` | TOML (section 5.5, `schemas/workflow.v1.json`) |
| Workflow run history | data folder, `workflow-runs.jsonl` | JSON lines, the 500 newest runs; how each step went, never its text |
| Secrets (plugin passwords, OAuth tokens, API keys) | OS keychain; where there is none, data folder, `secrets.enc` | `secrets.enc`: one JSON object encrypted with XChaCha20-Poly1305 (a version byte, the 24-byte nonce, the ciphertext), its key in `secrets.key`, readable only by the user, as the clipboard key is kept without a keychain. Settings says "stored in an encrypted file because no keyring is available" beside API keys and plugin passwords |
| AI models | data folder, `models/<id>/` | GGUF files, `installed.json` with their checksums, the refreshed `manifest.json` |
| AI chats | data folder, `ai-chats.sqlite` | SQLite |

### 8.1 Files the user edits

`spellbar-config` reads and writes files the user may also edit by hand. Writes go to a
temporary file that is synced and renamed over the original, so an editor or sync tool never
sees half a file, and the file's permissions are kept. A watcher on the folder reports
changes made by others after a short debounce and skips the app's own writes by their
content hash, so saving from the app never reloads.

Files that hold a list of entries share two pieces: `ConfigStore` keeps the parsed file in
memory and follows the disk, and `list::ListDocument` edits a `[[key]]` list in place.
Edits start from the file on disk, so a hand edit the watcher has not seen yet is never lost;
a file that does not parse is never overwritten, and the entries read last stay in use until
it is fixed. Each entry has an `id`, derived from its name when the user leaves it out and
written in on the first edit, so renaming keeps it. A changed value keeps the comment after
it. Snippets and quicklinks use both.

**Snippets** live in `snippets.toml` in the config folder, a list of `[[snippets]]` tables
with `name`, `text` and optionally `keyword`, `id` (derived from the name when missing),
`expand = false` and `trigger`, plus an `[expansion]` table (`enabled`, `trigger`,
`exclude-apps`). Edits from the app go through `toml_edit`, so comments, ordering and unknown
keys survive; multi-line texts are written as literal strings. A file that does not parse is
never overwritten: edits are refused with the parser's message until it is fixed. Problems in
single entries (a missing text, a keyword with spaces or used twice, an unknown trigger) leave
that entry out or drop the bad setting, and are listed in Search Snippets and in the
snippet's detail. Import reads JSON (`[{"name", "text", "keyword"}]`) or a snippets file,
skips exact duplicates and drops keywords already in use; export writes the JSON form.

Keywords expand as soon as they are typed (`trigger = "immediately"`) or when a space,
punctuation, Enter or Tab follows (`"after-delimiter"`, which keeps the delimiter). The longest
matching keyword wins, and a keyword that starts with a letter or digit only matches at the
start of a word, so `addr` does not fire inside `mailaddr`. Nothing expands in Spellbar's own
windows (the user may be typing a keyword into the snippet form), in password managers, or
in the apps the user excludes. The typed keyword is removed with backspaces, then the
rendered snippet is inserted as described in section 5; a snippet with arguments that have no
default opens the bar with a form asking for them, then inserts into the app the user typed
in.

**Quicklinks** live in `quicklinks.toml`, a list of `[[quicklinks]]` tables with `name` and
`link`, and optionally `id`, `open-with` (an application ID) and `icon` (an emoji). A link
that starts with a URL scheme is a URL and its placeholder values are percent-encoded (unless
`| raw`); anything else is a file or folder path rendered as written, with `~` for the home
folder; a link that starts with a placeholder is decided by what it renders to. Up to three
`{argument}`s are asked inline in root search, more in a form. A link that reads `{selection}`
is filled in after the bar hides and focus returns. "Open with" hands the URL or path to the
chosen app (section 5); when that app is gone the quicklink says so instead of falling back.
Browse Quicklink Presets adds ready-made search engines and sites as ordinary entries.

**Widgets** (`widgets.toml`) lay out widgets (EXT-5): `[[row]]` placements for the bar's
widget row, `[[desktop]]` widgets with `level` (`"desktop"` below other windows or `"normal"`),
`locked` and `positions` per display arrangement, and a `[dock]` with `enabled`, `edge`,
`auto-hide`, `display` and `[[dock.items]]`. Each placement has an `id`, a `widget`
(`builtin:<name>` or `plugin:<plugin ID>/<name>`), a `size` and string `options`. Customize
mode and moving widgets write it; edits by hand apply at once, and a widget that is not available
(its plugin removed or turned off) keeps its place and says so.

**AI commands** (`ai-commands.toml`, AI-4) are `[[commands]]` tables with `name`, `prompt`
(with the placeholders of snippets and quicklinks: `{selection}`, `{clipboard}`,
`{argument name="Tone" options="friendly,formal"}`…), `system` (instructions for the model;
the default ones when absent), `output` (`"view"` shows the answer in the bar, `"replace"`
pastes it over the selection, `"copy"` copies it) and an optional emoji `icon`; each gets a
stable `id` on first save. They are root search commands `ai-commands:<id>` with their
arguments, and are edited in Settings › AI or by hand; a broken entry is listed there with
its problem and left out.

**MCP** (`mcp.json`, AI-6) holds `servers` (each with `name`, `enabled` and a `transport`:
`{ "kind": "stdio", "command", "args", "env" }` or `{ "kind": "http", "url", "headers" }`) and
`server`, Spellbar's own: `enabled`, `port`, `exposed` (tool keys) and `clients` (`name`,
`approved`, `lastSeen`). Settings › AI writes it.

**AI presets** (`ai-presets.json`, AI-11) holds `presets`, each with `id`, `name`,
`instructions` and optionally `model` (a manifest ID), `provider` (a provider's ID),
`temperature` (0 to 2) and `tools` (tool keys; every tool when absent). Settings › AI writes
it.

**Focus presets** (`focus-presets.json`, FOCUS-1) holds `presets`, each with `id`, `name`,
`mode` (`"block"` or `"allow"`), `categories` (built-in lists: `social`, `video`, `news`,
`games`, `shopping`, `chat`), `apps` (names or IDs) and `sites` (domains; a pasted URL keeps
its host). A new file starts with Deep Work and Deep Work, No Chat. Settings › Focus writes
it; hand edits apply at once, also to a running session.

**AI providers** (`ai-providers.json`, AI-7) holds `providers` (each with `id`, `name`,
`kind`: `openai`, `anthropic`, `ollama` or `lmStudio`, `baseUrl` and `model`) and `features`,
which maps a feature (`chat`, `quick-ai`, `commands`, `translate`, `extensions`) to a provider's `id`.
Settings › AI writes it; API keys are in the credential store, not here.

**AI tool policies** (`ai-tools.json`, AI-5) map tool keys (`spellbar:search-files`,
`plugin:acme.issues/create-issue`) to `"allow"`, `"ask-once"`, `"ask"` or `"off"` under
`policies`; tools not listed keep their defaults. Settings › AI › Tools, the privacy
dashboard and Always Allow on a tool card write it.

**Commands** (`commands.toml`) hold the user's settings for single items, keyed by item ID
(BAR-5, BAR-8, APP-2): a top-level `favorites` list in display order, and per item a
`[commands."<item ID>"]` table with `alias`, `hotkey` (such as `"Ctrl+Alt+T"`; modifiers
Ctrl, Alt, Shift and Super, which is Cmd on macOS), `hotkey-mode` (`"toggle"` hides an app
that is in front, `"open"` by default) and `enabled = false` (left out of root search and the
empty state; its hotkey still works). Spellbar adds actions for them to every root result and
empty-state item: Add to / Remove from Favorites (⌘⇧A), Move Up / Down in Favorites (⌘⌥↑ /
⌘⌥↓), Set / Edit Alias… and Remove Alias, Set / Change Hotkey… and Remove Hotkey. Answers,
fallbacks and per-query items (file search) get none, since they have no stable place in a
snapshot. These actions never record a selection and run without the item's arguments.
Edits go through `toml_edit`: comments survive, and a favorite that moves takes the comments
on its line and above it along. Problems in single settings (an alias with spaces or used
twice, a hotkey that does not parse or is used twice, an unknown key) are logged and leave
that setting out; unknown keys are kept. A `[scopes]` table sets the keywords of search
scopes (section 4) by scope ID: a keyword, a list of keywords, or `false` to turn the scope
off. Applications also keep how they start (APP-2): `arguments` (a list), `environment` (a
table of strings), `working-directory` (absolute or `~`) and `run-as-administrator` are the
default preset, which Open, the alias and the hotkey use, and `[[commands."<item ID>".presets]]`
tables with a `name` and the same keys add an "Open with “name”" action each
(`spellbar_builtins::customize::launch`; the desktop app hands them to the applications
provider as `AppLaunch` whenever the file changes). The settings window edits them in
Settings › Commands › Launch…, with the arguments as one shell-quoted line and the
environment as `NAME=value` lines, and refuses administrator rights where the platform cannot
grant them (macOS; Flatpak, Snap and packaged Windows apps; Linux without `pkexec`). The
applications provider adds Quit and Force Quit… to every app: `spellbar_platform::apps::quit`
uses `NSRunningApplication terminate`/`forceTerminate` for the bundle ID on macOS, and
elsewhere asks the top process of each tree the app runs (`is_app_process`) to quit
(`WM_CLOSE` to its windows, `SIGTERM`) or ends it (`TerminateProcess`, `SIGKILL`); Force
Quit asks first. The alias form refuses an alias that any other item
has, its own or the user's, and names that item; the hotkey form refuses a chord another
item has, Spellbar's own hotkey, and one the OS will not register (Spellbar registers and
releases it to find out).

On Wayland (`portal_hotkeys` in the app, `spellbar_platform::global_shortcuts`), one
`org.freedesktop.portal.GlobalShortcuts` session binds the bar's hotkey (`bar`) and every item
hotkey (`item:<item ID>`), each with its chord as `preferred_trigger` in the XDG shortcuts
notation (`Hotkey::to_xdg_trigger`, `CTRL+ALT+t`) and a description. The app registers its ID
with `org.freedesktop.host.portal.Registry` first, opens the session on a thread of its own
at start and binds whatever is wanted, again after each change; desktops let a session bind
once, so a refused second bind closes the session and binds in a new one. `Activated`
signals of the current session run the bar's toggle or the item. Until the session is open
the wanted hotkeys are only remembered, and the hotkey forms accept any chord, since the
desktop decides. Without the portal (wlroots desktops, GNOME before 48) the app falls back to
the global shortcut plugin (which reaches X11 apps only) and `hotkey_support` reports
`unavailable`, so Settings › General and onboarding say to bind `spellbar toggle`.

Item hotkeys are registered through the same global shortcut layer as the bar's hotkey, and
re-registered whenever the commands file changes. A press runs the item's primary action like
Enter in the bar (window commands act on the window in front); an item that needs arguments
opens the bar on itself like a link without values (fields prefilled with the values it last
ran with, the first missing one focused), and one whose action asks for confirmation opens it
with that question; an
application in toggle mode whose window is in front has its windows minimized instead. Hotkeys
the OS refuses after a hand edit are named in the HUD.

**Overrides per system and per computer** (SET-3, SET-4). Every table of `settings.toml` may
be repeated under `[os.<os>.<table>]` (`<os>` is `macos`, `windows` or `linux`) and
`[machine.<name>.<table>]`, where `<name>` is the host name in lower case with runs of other
characters turned into `-` (`.local` dropped; `general::machine_key`), set once at start
before the file is read. Precedence, per key: this computer's table, then this system's, then
the shared `[<table>]`, then the default. A wrong value in an override reports the problem
under the key (prefixed with the override's table, `in [os.linux.bar]: …`) and falls back to
the default, not to the next layer, so a mistake is visible. Other systems' and computers'
tables are kept and checked for unknown keys (and unknown systems) wherever the file is read.

An edit goes where this computer's value comes from: a table pinned to this computer
(`[machine.<name>.<table>]` exists; `SettingsFile::pin`, Settings › Sync & Backup), else the
most specific override that has the key, else the shared table, so syncing never spreads a
value meant for one computer or system. Pinning copies the values that apply here (the
system's over the shared ones) into the computer's table; unpinning deletes it.
`SettingsState` carries `os`, `machine`, `pinned` and `overrides` (`{ key, layer }` with
`layer` `machine` or `os`, for known settings only). The settings window marks those rows
"This computer only" or "<system> only" and offers Use Shared Value
(`remove_setting_override`), which deletes the key from the layer it came from, so the next
layer applies: empty `[os.…]` tables go with it, a pinned table stays pinned.

**General settings** live in `settings.toml` (`spellbar_builtins::general`), edited through
`toml_edit` like the other files: a change rewrites one value in place, so comments, order and
unknown keys survive, and the file is created with a commented header. Keys, all optional:

| Key | Value |
| --- | --- |
| `[general] launch-at-login` | `false`; kept in sync with the OS login items (autostart plugin) |
| `[general] show-in-tray` | `true`; the tray or menu bar icon (Open Spellbar, Settings…, Quit) |
| `[general] check-for-updates` | `true`; look for a new version a minute after the start and then daily, and notify once per version (section 12) |
| `[appearance] theme`, `theme-id`, `reduce-motion` | `"system"`, `"light"` or `"dark"`; the theme's ID, `"spellbar.default"` (EXT-10: the user's `themes/<id>.json` in the config folder, an installed theme in `themes/<id>/` of the data folder, or a built-in one); `false` |
| `[bar] hotkey` | `"Alt+Space"`; `""` for none (then `spellbar toggle` or a link) |
| `[bar] pop-to-root-after` | seconds the bar may stay hidden and still open where the user left it (90; 0 always starts over; at most 86400) |
| `[fallbacks] order`, `disabled` | item IDs (section 4) |
| `[clipboard] history`, `keep-days`, `max-items` | `true`; 30 (0: no age limit); 1000 |
| `[clipboard] exclude-apps` | apps whose copies are never recorded: bundle IDs on macOS, app names elsewhere |
| `[clipboard] ignore-passwords` | `true`: skip concealed and transient copies and the built-in list of password managers |
| `[files] roots`, `include-hidden` | folders file search indexes (absolute or `~`; empty: the home folder); `false` |
| `[clipboard] recognize-text` | `true`; read the text (text recognition) and QR codes in copied images (CLIP-3) |
| `[files] contents-in-root` | `false`; root search also lists files whose contents match (FILE-3, FILE-6) |
| `[files] content-index`, `system-content-search` | `true`, `true`; keep Spellbar's own content index; also ask the system's index (FILE-3, FILE-6) |
| `[files] content-kinds` | kinds the content index reads: `"text"`, `"code"`, `"pdf"`, `"office"`, `"images"` (all by default) |
| `[files] content-max-mb`, `content-excluded`, `pause-on-battery` | 25 (1–1024), larger files are not read; folders whose files are not read (absolute or `~`); `true`, wait for a charger |
| `[automations] shortcuts-in-root` | `true`; on macOS every shortcut is a command in root search (SYS-3) |
| `[window-management] gap` | pixels around windows Spellbar moves (0–64) |
| `[notes] folder`, `in-root` | `""`: `notes/` in the data folder, else a folder (absolute or `~`); `true`: note titles in root search (NOTE-1) |
| `[focus] default-minutes`, `preset` | 25 (1–720); `"deep-work"`, a preset's ID in `focus-presets.json` or `"none"` (FOCUS-1) |
| `[focus] blocked-apps` | `"minimize"` (and offer to quit), `"quit"` or `"warn"` |
| `[focus] do-not-disturb`, `focus-bar` | `true`: turn on Do Not Disturb during sessions where the system allows it; `true`: show the floating focus bar |
| `[ai] download-model` | `false`; download the recommended model when no chat model is installed (asked during onboarding) |
| `[ai] model` | `""`: the best installed model; else a manifest ID |
| `[ai] context-length` | 8192 tokens (1024–131072), never more than the model was trained for |
| `[ai] threads`, `gpu` | 0: all cores but one, at most 8; `true`: offload to the GPU where a backend exists |
| `[ai] idle-minutes` | 5 (0–1440); minutes before the AI runtime stops and frees the model's memory |
| `[ai] memory-limit-gb` | 0: 80% of the computer's memory; a model that needs more is not loaded |
| `[ai] keep-chats` | `true`; `false` keeps chats in memory until Spellbar quits |
| `[ai] translate-to` | `""`: the system's language (`LC_ALL`, `LC_MESSAGES`, `LANG`), else English; else a language's English name |
| `[plugins] dev-folders` | plugins in development: a folder with `spellbar.json`, or a folder whose subfolders hold plugins (absolute or `~`); loaded again when the list changes or with Reload Plugins |
| `[plugins] disabled` | IDs of plugins the user turned off (Settings › Privacy): their commands leave root search, background and tray commands stop and they refuse to start |
| `[advanced] log-level` | `"error"`, `"warn"`, `"info"` (default), `"debug"`, `"trace"` |

A value that is wrong (wrong type, out of range, a hotkey that does not parse) is reported by
key with a message, and its default is used; an unknown key is reported and kept. A file that
does not parse keeps the last good settings in use, and edits are refused until it is fixed.
Every change, from the settings window or by hand, is applied by diffing the old and new
settings: the hotkey is re-registered (a refused one is named in the HUD), the tray icon,
login item and log level follow, the engine gets the new fallback order, and the clipboard
watcher, its limits and the file index are reconfigured without a restart.

**The settings window** (SET-1, SET-9) is a second webview window, label `settings`, built
from its own page (`settings.html`, same Vite app and design tokens). It is a normal decorated
window of 900×640 logical pixels (720×480 at least), created on demand and reused: opening it
again focuses it and shows the page asked for. Its size and position are saved in the data
folder (`settings-window.json`, not the config folder, which users sync between computers)
when it closes or the app quits, and restored when that place is still on a display. While it
is open on macOS the app becomes a regular app with a Dock icon, so it can be switched to.
It opens from the tray menu (Settings…), the root command Open Settings (`mod+,` in the bar,
which hides the bar first), `spellbar://settings/<page>` and `spellbar settings [page]`; pages are
`general`, `appearance`, `commands`, `fallbacks`, `clipboard`, `files`, `window-management`, `snippets`,
`quicklinks`, `scripts`, `advanced` and `about`. The window talks to the main process only
through typed commands (`settings_state`, `update_setting` with one `SettingChange`,
`command_list`, `set_command_alias`/`hotkey`/`enabled`, `fallback_list`, …) and learns about
changes, its own and hand edits, from the `settingsChanged` and `commandsChanged` events, so
it always shows the files. The Commands table edits `commands.toml` through the same
`ItemSettings` checks as the bar's alias and hotkey forms, so both refuse the same things with
the same messages. Problems of the file show above the page and next to the setting they
belong to. A sidebar search finds every setting by its label, its page and extra keywords,
then scrolls to it and focuses its control. Every control is labelled for screen readers,
the window is fully usable from the keyboard (arrows in the sidebar and in choices, Alt+↑/↓
to reorder fallbacks, `mod+F` to search), focus rings are always visible, and animations stop
when the OS or `reduce-motion` asks for it.

**Onboarding** (SET-2) is a third webview window, label `onboarding`, from its own page
(`onboarding.html`): 760×560 logical pixels, not resizable, in the settings window's style. It
opens at the first start on a computer, and again from Run Setup Again on the Advanced
settings page, `spellbar://onboarding` and `spellbar onboarding`. Its steps are Welcome, the bar's
hotkey, permissions, file search folders, clipboard history, the on-device model (turning it
on downloads the recommended model in the background, with its progress on the step) and a
last page of tips that opens the bar. The permissions step is left out where there is nothing to
grant or explain (Windows, X11); on macOS it lists Accessibility, Input Monitoring and the
optional Full Disk Access, Contacts and Calendars with their status, checked again every 1.5 seconds so a grant in
System Settings shows without a click, and a button that shows the system's prompt or opens
the permission's page. A permission the keyboard monitor only picks up at start turns the
last button into Restart Spellbar. On Wayland the step explains binding `spellbar toggle`, the
clipboard read through Xwayland, and the features not available there. Every choice is a
`settings.toml` change through `update_setting`, saved as it is made, so the settings window
and onboarding never disagree and leaving early (Skip Setup, or closing the window) keeps
what was chosen and the defaults for the rest. The hotkey step offers three suggestions per
platform, each checked like the settings check a hotkey (`check_bar_hotkey`) and disabled with
the reason when another item or application holds it; while the step is open the bar's
hotkey is reported to the window (`listen_for_bar_hotkey`, the `barHotkeyPressed` event)
instead of opening the bar, so the user can try it.

Whether onboarding ran is recorded in `onboarding.json` in the **data folder** with a version
and how it ended (finished, dismissed, or an existing install). The data folder rather than
the config folder because the config folder is the one users sync: a new computer whose
settings came along still needs its own permissions and hotkey check. Without a record,
onboarding opens at start, unless the data folder already has the database from an earlier
run (an install from before onboarding existed), which is then recorded instead. Closing the
window counts as done, so it never nags; quitting before deciding shows it again at the next
start. A record from an older onboarding version shows it once more (the version is raised
only for a step everyone must see), and a damaged record counts as done.
`SPELLBAR_SKIP_ONBOARDING` starts without it, for automated runs.

**Script commands** read `scripts.toml` from the config folder: a `directories` list of
folders, absolute, relative to the config folder or starting with `~`. A commented template
is written when it is missing. Add Script Directory and removing a folder in Manage Script
Commands edit it through `toml_edit`, so comments survive; a file that does not parse is
never overwritten, and the folders read last stay in use until it is fixed.

**File search** reads `file-index.ignore` from the config folder: `.gitignore` syntax,
applied to every indexed root on top of the built-in rules, with `!` lines bringing back what
those leave out (section 5.1). A commented template is written when it is missing, and saving
it re-applies the rules to the index.

Folders follow each OS's conventions. They are resolved once, at start, by the desktop
crate's `paths` module, which every part of the app asks (never Tauri's path resolver):
`SPELLBAR_DATA_DIR`, else the OS's data folder; `SPELLBAR_CONFIG_DIR`, else the folder chosen
in Settings › Sync & Backup (`configFolder` in the data folder's `sync.json`), else the OS's
config folder. Both variables take `~/` paths. On macOS and Windows the OS puts config and data
in the same folder, so choosing a config folder is how those systems sync (section 8.3).

### 8.2 The product's name

`brand.json` is the one place the name is defined: display name, slug, app identifier and
repository, and under `previous` the names the product had before, newest first (it was
called Glinto until 2026-12). `pnpm rename-brand --name <Name>` rewrites every tracked file
and path from the current values to new ones: every casing (`Name`, `slug`, `SLUG_`,
`slug_` in identifiers), crates, npm packages and their scope, binaries and the command line,
the plugin CLI, the manifest and package file names, the link scheme, environment variables,
the identifier and repository links. It moves renamed folders as a whole, records the old
name under `previous`, regenerates `crates/<slug>-core/src/brand.rs` and the link schemes in
`tauri.conf.json`, and lists files that still mention the old name in another spelling.
Running it again changes nothing; `pnpm test` fails when the generated files are stale.

Folders, credential store entries and the login item are named after the identifier and
name, so the app carries over what an earlier name left (`rebrand` in the desktop crate),
before anything opens its folders:

- The newest earlier name with a config or data folder that has no `MIGRATED` note is
  carried over. Each folder is copied to a staging folder beside the new one, files named
  after the old name (`<slug>.db` and its journal) are renamed, and the copy is moved into
  place with one rename, so the new folder is complete or absent; a staging folder left by
  an interrupted start is removed first. A new folder with anything in it is never touched.
  The old folder stays, with a `MIGRATED` note saying where it went. Caches and logs are not
  carried over.
- Built-in commands' provider is the slug, so their IDs move to the new one: in the database
  (`Store::rename_provider`: frecency, usage, arguments), and in `commands.toml` and
  `settings.toml` (quoted IDs only; snippets and other user text are left as written).
- The clipboard key is copied to the new credential store service unless that has one; plugin
  passwords are copied the first time they are read, and deleting one deletes the old entry
  too. The old name's login item is removed; the settings create the new one.
- Links with the scheme of an earlier name marked `linkAlias` still work, and IDs of the old
  built-in provider in links and `run` name the new one. Script command keys with an earlier
  name's prefix (`@<old slug>.title`) still count, with a warning.
- What happened is logged at start (target `rebrand`).

### 8.3 Sync, backups and packs

`spellbar-sync` holds the logic, free of Tauri; the desktop crate's `sync` module runs it
(`SyncRuntime`: a schedule thread that wakes every minute, the window's commands, a
`sync-changed` event) and Settings › Sync & Backup shows it.

**Which files sync** (`scope::RULES`) is one list. *Synced* files are exported, backed up and
committed: `settings.toml`, `commands.toml`, `snippets.toml`, `quicklinks.toml`,
`scripts.toml`, `scripts/`, `ai-commands.toml`, the AI presets, providers, tools and
`mcp.json`, `workflows/`, `window-layouts.toml`, `themes/`, `focus-presets.json`,
`widgets.toml`, `file-index.ignore`, `packs.toml` and `notes/` (when the notes folder is inside
the config folder). *Local* files are backed up but never leave the computer: `plugins.lock`
(its plugins are installed per computer), `MIGRATED`, and any file Spellbar does not know.
*Secret* files are never copied (`mcp-token`). Hidden files are not config files. Secrets
proper stay in the OS credential store and are never in the config folder.

**Per-computer settings.** A synced `settings.toml` holds every computer's values in
`[machine.<name>.<table>]` and every system's in `[os.<os>.<table>]`; precedence, where edits
go and pinning are described with the file (section 8.1). Settings › Sync & Backup pins tables
to this computer and lists the values that come from an override.

**Merging.** `diff` is a line diff (longest common subsequence) with unified previews;
`merge::merge_text` is a three-way merge in the style of diff3: changes on one side apply,
the same change on both applies once, and overlapping or adjacent changes are a conflict,
marked `<<<<<<< this computer` / `=======` / `>>>>>>> other computer`. `merge_trees` merges whole
folders: a file changed on one side takes that side, a delete against a change, two different
new files and any binary change are conflicts (`both-changed`, `both-added`, `deleted-here`,
`deleted-there`). Conflicts are decided per file: keep this computer's, take the other's, or
edited text, which is refused while it still has markers.

**Git sync.** Settings › Sync & Backup connects the config folder to a remote and branch
(`git init` through `gix`, `origin`, and a `.gitignore` that leaves out every non-synced
file). A sync commits the synced files that changed, fetches the branch, and then is up to
date, fast-forwards, pushes, or merges against the merge base (an empty base for unrelated
histories). A merge with conflicts writes nothing and pushes nothing: the conflicts go to the
window, which runs the sync again with the decisions. Before a sync writes files a backup is
made, and a failed backup stops it. Files are written atomically and the index is rewritten
from the new tree, so `git status` stays clean. `gix` cannot push, so pushing is Spellbar's
own: the receive-pack handshake over `gix`'s transports, one update command, and a pack of
every object the remote lacks (whole objects, no deltas), then the report-status is read.
HTTPS takes a token kept in the OS credential store (`git-sync-token`), else the user's git
credential helpers (never prompting); SSH goes through the `ssh` program and its agent. The
schedule syncs at start and every 5 to 1440 minutes (15 by default) when turned on; a
conflict found on the schedule waits for the user and is notified once.

Synced folders of other services need nothing from Spellbar but the folder. Copies they leave
on conflicts (`name (conflicted copy …).ext`, `name.sync-conflict-….ext`, `name 2.ext`) are
listed with a diff against the file, to use in its place or delete.

**Moving the config folder.** Moving previews the target: whether it holds settings (another
computer's) and what copying this computer's files would replace. *Copy mine* copies the
synced and local files over; *use theirs* keeps the target's. Either way a backup is made
first, `sync.json` records the folder and the app restarts. `SPELLBAR_CONFIG_DIR` wins over
the choice and turns moving off.

**Archives.** Export writes the synced files to one `.spellbar-settings` zip: a
`spellbar-archive.json` manifest (format, app version, time, computer, reason, a SHA-256 of
the files, the list) and the files under `files/`. Import previews each file's diff, imports
the ones left checked after a backup, and refuses paths that leave the folder, unknown
formats, files over 8 MiB, more than 10,000 files and archives over 256 MiB. Backups use the same format.

**Backups.** `data/backups/<YYYY-MM-DD_HH-MM-SS>-<reason>.zip` of the synced and local files,
made on a schedule (every 1 to 168 hours, daily by default) and before every import, restore,
sync that writes, move and pack change; a backup equal to the newest one is skipped. Retention
keeps the newest *N* (10), then the newest of each of the last *D* days (14) and of each of the
last *W* weeks (8, weeks starting on Monday, in local time); backups made by hand are kept
until deleted. Restore previews the diff, writes only the checked synced files (never local
ones) and backs up first.

**Packs** (SET-11). A pack is a git repository (or folder) laid out like a config folder,
with `spellbar-pack.json` (`schemas/pack.v1.json`: `name`, `title`, `description`, `author`,
`version`). Its items are quicklinks, snippets, AI commands, window commands and window
layouts (entries of the matching TOML lists) and scripts, workflows and themes (files). Adding
one fetches it through the store's git client and plans each item: add, update, unchanged or,
for updates, remove. An item needs a decision when the user has one with the same ID, another
pack owns it, or the user changed it since the pack installed it; it then stays as it is unless
the user ticks it. `packs.toml` records each pack's URL, reference, commit, automatic updates
and the items it owns with a fingerprint (canonical JSON of the entry, or the file's bytes), so
removing a pack takes away only its items and keeps the ones the user changed unless asked.
When the pack replaced an item (the user's, or another pack's), the record also keeps that item
as it was before (`before`: the entry as TOML, a file's text, or its bytes in hexadecimal);
removing the pack, or an update that drops the item, writes it back instead of deleting it.
Packs are checked for new commits once a day; with automatic updates on, an update installs
when it needs no decision. Make a Pack writes chosen items into a folder, commits it and, when
asked, pushes it with the same push as git sync.

## 9. Windows and animation

- The bar window is created once at the largest size it can take and never resized by the OS;
  the visible panel inside it animates height with transforms. This avoids blank frames and
  layout thrash on resize, a known webview problem.
- Showing the bar: the window is already painted while hidden (kept rendered off-screen or at
  zero opacity), so showing it is a single compositor change; the panel then plays a 120 ms
  fade and 0.98 → 1 scale.
- All animations respect the OS "reduce motion" setting.
- Webview renderers are kept warm and throttling of hidden windows is disabled where the
  platform allows it.

## 10. Security

- Tauri capabilities are scoped per window; the bar webview can call only the commands it needs.
- Strict CSP in all webviews; no remote content in privileged webviews.
- Plugins never receive OS handles; they receive results.
- Official marketplace packages are built by CI from reviewed source, hashed and signed with
  build attestations (minisign, Ed25519); the app verifies the catalogue's signature, the
  package's hash and the attestation before installing. Packages from added marketplaces and
  direct installs are pinned to a commit or checksum and labelled with their source. Nothing
  installs without the disclosure dialog, and updates that widen capabilities ask again
  (extensions spec, sections 7.4 to 7.7).
- The store fetches only what the user asked for (the official catalogue once the store is
  opened, marketplaces they added, packages they install), over HTTPS through the system's
  proxy; downloads are checked in the cache folder before they are unpacked.
- App updates are signed; the updater rejects unsigned or mismatched builds.
- Security issues follow the private disclosure process in `SECURITY.md`.

## 11. Testing and quality gates

| Level | Tools | Runs |
| --- | --- | --- |
| Rust unit and integration | cargo-nextest, insta snapshots | every PR, all three OSes |
| TypeScript unit and component | Vitest + Testing Library | every PR |
| UI end to end | Playwright against the UI with a mocked IPC layer | every PR |
| App end to end | WebDriver (`tauri-driver`) on Linux and Windows | every PR touching the app |
| Performance | `spellbar-perf` (`pnpm perf`): search latency, engine and app start, bar show time, memory; criterion benchmarks for finer work | every PR, compared with `master` |
| Plugin SDK contract | the same headless test runner plugin authors use | every PR |
| AI quality | `pnpm ai:eval`: task suites with pass rates (AI spec §7) | by hand, and the optional AI evaluation workflow |

CI fails on lint warnings, type errors, coverage drops in core crates, and benchmark
regressions beyond 10 %.

### Performance harness

`crates/spellbar-perf` measures what the budgets of the product spec (§7) are about and
checks the results against `crates/spellbar-perf/budgets.toml`. `pnpm perf` runs it in
release; the `perf` workflow runs it on every pull request and on `master` under Xvfb.

| Metric | What is measured | Budget |
| --- | --- | --- |
| `search-keystroke-10k-p95-ms` | Every prefix of eight typed queries (words, an abbreviation, accents, a miss, arithmetic) against a root search engine over 10,000 synthetic apps, commands, quicklinks and snippets with the calculator and history, 20 rounds | 16 ms (product: keystroke to results) |
| `search-keystroke-100k-p95-ms` | The same over 100,000 items, 5 rounds | 80 ms (a guard against work that grows with the corpus) |
| `engine-ready-10k-ms` | Indexing 10,000 items and answering the first search, best of three | 100 ms |
| `engine-memory-100k-mb` | Resident memory the engine over 100,000 items adds | 150 MB |
| `app-cold-start-ms` | Starting the release app (empty home, no onboarding) until the bar's page has rendered its first state | 1.5 s (product: cold start) |
| `app-bar-show-p95-ms` | `spellbar show`, 30 times: from the moment the app starts showing the bar (the hotkey's path) until the page has painted it, after two animation frames | 80 ms (product: hotkey to first paint on Linux) |
| `app-idle-memory-mb` | The proportional set size (shared pages divided among the processes sharing them) of the app and its webview processes, idle after the shows | 400 MB, a regression guard: the product target of 150 MB is not met yet (about 330 MB without plugins, December 2026) |

The app reports what it painted only when `SPELLBAR_PERF_REPORT` names a file
(`apps/desktop/src-tauri/src/perf.rs`): one JSON object per line, `ready` with the wall-clock
time and `barShown` with the milliseconds since the show started. The harness starts the app
with its own `HOME` and XDG folders, so nothing of the person running it is read.

A run fails when a metric is over its budget, or when a metric in `[regression] compare` grew
by more than 10 % plus a little slack (1 ms, 5 MB) over the last run on `master`, which the
workflow keeps in the Actions cache. Only metrics stable on shared CI machines are compared
(search latency, the engine's and the app's memory); the app's times are held to their budgets
alone. The app measurement is Linux-only, so the
macOS and Windows hotkey budget (50 ms) is not measured in CI; the hotkey-to-paint time there
covers the same path from `bar::show` and can be measured the same way by hand.

## 12. Distribution and updates

- Release management: release-please with conventional commits, one version for the app and
  independent versions for the SDK and CLI packages.
- Release management in practice: `release-please-config.json` has two components, the app
  (`.`, tags `v*`, version in `tauri.conf.json`, `apps/desktop/package.json`, the Cargo
  workspace and its `Cargo.lock` entries) and the SDK (`@spellbar/api` and `@spellbar/cli`,
  linked versions, tags `api-v*` and `cli-v*`, never marked latest). The app's GitHub release
  starts as a draft and `release.yml` publishes it once every file is uploaded
  ([docs/releasing.md](../releasing.md)).
- Builds: macOS `.dmg` per architecture (Apple silicon and Intel; llama.cpp is compiled
  natively on each runner), Windows NSIS `.exe` (x64, ARM64) and `.msi` (x64; WiX cannot
  target ARM64), Linux AppImage, `.deb` and `.rpm` (x64, ARM64). Both sidecars are built per
  target by `scripts/build-sidecars.mjs` and bundled as `externalBin`; the Windows x64 and
  Linux x64 AI sidecars use Vulkan. macOS builds are signed with a Developer ID and notarised
  when the secrets exist (ad hoc otherwise), Windows builds with Azure Trusted Signing or a
  certificate; every file gets a build provenance attestation and a line in `SHA256SUMS`.
- Updates: the Tauri updater (`tauri-plugin-updater`, `src-tauri/src/updates.rs`) reads
  `latest.json` from the latest GitHub release, picks the entry for its platform and installer
  (`<os>-<arch>-<app|nsis|msi|appimage|deb|rpm>`), checks the minisign signature against the
  public key in `tauri.conf.json` and installs. Each platform entry also carries the package's
  `size` in bytes (`scripts/release-assets.mjs`), which the available state passes on so
  Settings › About says how much there is to download. Settings › About shows the state (`UpdateState`,
  `UpdateChanged` event; commands `update_state`, `update_check`, `update_install`,
  `update_restart`). Development builds, builds without a public key and copies a package
  manager installed (a `package-manager` file next to the executable or in
  `<prefix>/share/spellbar/`, or Flatpak) do not update themselves and say why.
- Package managers (Homebrew, winget, Scoop, AUR) are fed from the same release assets:
  `scripts/update-packaging.mjs` writes `packaging/` from the release's `SHA256SUMS`. Flatpak
  waits for `flatpak-spawn --host` support in the platform layer.
- Models and marketplace bundles are published as GitHub release assets as well; nothing
  needs a server.
