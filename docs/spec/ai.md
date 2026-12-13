# On-device AI

Status: AI-1 to AI-7, AI-9 and AI-11 implemented · Last updated: 2026-12-13

## 1. Goals

- Useful AI with no account, no server and no usage limits.
- Runs acceptably on a 2020-era laptop with 8 GB RAM; scales up on better hardware.
- Never loaded unless used; never keeps memory when idle.
- Reliable tool calls into plugins, gated by the same capability broker as everything else.

## 2. Runtime

- `spellbar-ai-host` is a sidecar process that links llama.cpp (`llama-cpp-2`); `spellbar-ai`
  holds its protocol and supervisor, the model manifest and downloads, and the chat history.
  Architecture section 3.2 has the details and why llama.cpp is linked rather than bundled as
  `llama-server`.
- Backends: Metal on macOS; the CPU everywhere. Vulkan (and CUDA for NVIDIA users) build in with
  `scripts/build-sidecars.mjs --ai-gpu vulkan|cuda`. Release builds for Windows x64 and Linux
  x64 use Vulkan (the release workflow installs the Vulkan SDK; the sidecar then needs the
  Vulkan loader, which GPU drivers install on Windows and the Linux packages depend on); ARM64
  builds run on the CPU.
- Started on the first AI request, exits after 5 idle minutes (`[ai] idle-minutes`). The main
  process streams tokens to the requesting view or window.
- Structured output with llama.cpp grammars generated from JSON Schemas: a tool call is held to
  the called tool's input schema from its opening tag on (a lazy grammar), and features that
  need JSON (language detection, translation) hold the whole answer to theirs.
- Tool calling uses the format the chat models were trained on: the tools as JSON lines in
  the system message, calls as `<tool_call>{"name", "arguments"}</tool_call>`, results as
  `<tool_response>` user turns (`spellbar_ai::tools`). The sidecar takes the calls out of the
  streamed text and ends the answer with them; the app's tool loop (`spellbar_ai::agent`)
  checks the arguments against the schema, asks the user when the tool's policy says so,
  runs it and asks the model again, at most 6 model calls per answer (the last one is
  offered no tools, so it must answer in text).
- Planned: embeddings (semantic file search, tool routing) with a small embedding model in the
  same sidecar.

## 3. Models

Models are published as assets on dedicated GitHub releases of this repository
(`models-<YYYY.MM>` tags), described by `models/manifest.json`:

```jsonc
{
  "format": 1,
  "release": "models-2026.12",
  "models": [
    {
      "id": "chat-small",
      "title": "Compact (recommended for 8 GB RAM)",
      "family": "Qwen3.5 2B",
      "description": "Writing help, summaries and quick answers on most laptops.",
      "license": "Apache-2.0",
      "licenseUrl": "https://github.com/DavidNiessen/spellbar/releases/download/models-2026.12/LICENSE-Qwen3.5.txt",
      "quantization": "Q4_K_M",
      "contextLength": 262144,
      "minRamGb": 8,
      "files": [
        { "name": "chat-small.Q4_K_M.gguf", "size": 0, "sha256": "…", "url": "…" }
      ],
      "capabilities": ["chat", "tools"]
    }
  ]
}
```

| Role | Default candidate | Approx. size | Notes |
| --- | --- | --- | --- |
| Chat, compact (`chat-small`) | Qwen3.5 2B, Q4_K_M | 1.3 GB | In the manifest; recommended for 8 GB machines. |
| Chat, mini (`chat-mini`) | Qwen3.5 0.8B, Q4_K_M | 0.5 GB | In the manifest; for 4 GB machines, and as a router later. |
| Chat, standard | Qwen3.5 4B, Q4 | ~2.7 GB | Not yet: needs splitting, since release assets are limited to 2 GiB each. |
| Embeddings | A small permissively licensed embedding model | 30–150 MB | Used for semantic search and tool selection. |
| Speech | A small Whisper-family model | ~150 MB | Dictation (AI-8). |

Rules for any model we publish:

- Licence must allow redistribution (Apache-2.0, MIT or equivalent); the licence file is
  published next to the model and shown in the app before download.
- The final choice is made by the evaluation suite (section 7), not by leaderboard numbers.
- Every file has a SHA-256 in the manifest; downloads are resumable and verified before use.
- Large files are split with llama.cpp's GGUF split format, which loads natively.
- `scripts/publish-models.mjs` computes sizes and checksums from the files, writes the
  manifest and, with `--upload`, publishes the release with `gh`.

The sizes and checksums in the manifest are those of the upstream GGUF files as their
publisher lists them; the `models-2026.12` release is not published yet. Publishing it with
the script recomputes both from the files uploaded.

## 4. Features

| ID | Feature | Behaviour |
| --- | --- | --- |
| AI-2 | Quick AI | Tab on a root query that names no scope sends it to the model; the answer streams into a Detail view with Markdown; ↵ (or ⌘J) continues in chat (an answer of a preset starts a chat with that preset, which the chat window shows and keeps), ⌘↵ copies, ⌘R regenerates, ⌘. stops. |
| AI-3 | Chat | Separate window: sidebar history with search over titles and messages, rename, delete, regenerate, copy, stop, instructions per chat, attachments (clipboard, the selection offered when opened from the bar), Markdown with tables. Stored locally in SQLite. Keyboard: ↵ sends, ⌘N new, ⌘F search, ⌘↑/⌘↓ switch, ⌘E rename, ⌘⌫ delete, ⌘I instructions, ⌘⇧V attach clipboard. Planned: pin, branch from any message, file and note attachments, `@` mentions, code highlighting. |
| AI-4 | AI commands | Built-ins: fix spelling and grammar, improve, shorter, longer, change tone, summarise, explain, translate. The user's prompts in `ai-commands.toml` with the shared placeholders (edited in Settings › AI); output in a view (rewrites show a word diff), copied, pasted, or replacing the selection. |
| AI-5 | Tools | Spellbar's own tools (current time, search files, read clipboard history, today's calendar, open a quicklink, create a snippet, list and start timers) and plugin tools, typed functions declared in the manifest (extensions spec §4.4). The model calls them with schema-checked input; each tool has an approval (always ask, ask once per chat, allow, off) set in Settings › AI › Tools, and calls that ask show a card in the chat. Plugin tools run in the plugin host with only `ai.tools` and the capabilities they list, approved on the card when still undecided. Planned: a short list selected by embeddings when there are many tools. |
| AI-6 | MCP | Client for MCP servers over stdio (a program Spellbar starts, with arguments and environment) or Streamable HTTP (`https://`, or `http://` on this computer, with headers), added in Settings › AI › MCP Servers. Over HTTP a request is answered with JSON or an event stream that may carry the server's notifications and requests first (`ping` is answered, other server requests are refused as unsupported); the `Mcp-Session-Id` and `MCP-Protocol-Version` headers go along with every message, a 404 for a session starts a new one, a GET stream carries what the server sends on its own when it offers one (not when it answers 405), a stream that breaks before its response is resumed with `Last-Event-ID` after the server's `retry` delay, and the session ends with a DELETE; their tools join the model's tools, keyed `mcp:<server>/<tool>`, and ask before each call (once per chat for tools the server marks read-only) until the user changes it. Spellbar's own server, off by default, listens on `127.0.0.1` (port 47731) and offers the Spellbar tools the user ticks; clients send the token from the `mcp-token` file in the data folder and are approved one by one in Settings. Protocol 2025-11-25 with `initialize`; servers without it (the stateless revision) are used without the handshake. |
| AI-7 | Other providers | Optional providers added in Settings › AI › Providers: OpenAI-compatible or Anthropic-compatible APIs (base URL, model, API key kept in the system keychain), and Ollama or LM Studio on this computer. Chosen per feature (chat, Quick AI, AI commands, translation); every feature uses the on-device model until the user picks a provider for it. Settings › AI asks for a model download only for the features that use the on-device model, and its introduction names the features whose text leaves the computer. Providers off this computer are marked as leaving it and need `https://`. `ai-providers.json` is followed on disk: a hand edit applies at once (a broken file keeps the last good providers and Settings says what is wrong). Each request is in the audit log, and the privacy dashboard lists the providers with the features that use them. |
| AI-9 | Translation | The Translate command, `translate <text> to <language>` in root search and Translate Selection, with the chat model held to a JSON Schema (the detected language, then the translation), streaming the translation into the bar with Copy, Paste, Replace Selection or Open in Translator. The Translator command opens the translator window: the text on the left (the selected text when it opens, the bar's text from Open in Translator, or typed and pasted), the translation streaming in on the right a moment after typing stops; the source language is detected and shown, or picked; the target language is picked and remembered as `[ai] translate-to` (Settings › AI), else the system's; Swap Languages (⌘⇧S) swaps the languages and the texts; Copy (⌘⇧C), Paste into the application in front (⌘↵), Stop (⌘.). The footer names who translates and whether the text leaves the computer. |
| AI-11 | Presets | Named assistants in Settings › AI › Presets: instructions, an on-device model or external provider, temperature and the tools allowed in chat. Each is an "Ask <name>" command in the bar and a choice in the chat window (kept per conversation). Shared as a JSON document copied to the clipboard and imported from it; what another computer lacks falls back to its defaults. `ai-presets.json` is followed on disk: hand edits reach the bar, Settings and the open chat window at once. Planned: attachments in a preset. |

## 5. Hardware handling

The model manager (Settings › AI):

1. Detects RAM and free disk space, and lists the backends the sidecar reports once it ran.
2. Recommends the largest model whose memory need fits, and shows download size, licence,
   progress (resumable, checked with SHA-256) and disk use.
3. Refuses to load a model that would need more than `[ai] memory-limit-gb` (80% of RAM by
   default), and shows each answer's speed in tokens per second.

Planned: GPU and VRAM detection, and a short benchmark after download that suggests the
smaller model when the larger one is too slow.

## 6. Privacy

- Prompts, attachments and answers never leave the machine unless the user picked an
  external provider (AI-7) for that feature; the provider is then named in the chat composer
  and in the answer's metadata, and each request is in the audit log under `ai.provider`
  (provider, model, feature and host, not the text).
- Chat history can be turned off (`[ai] keep-chats`) or deleted in Settings › AI. Planned:
  deleting it automatically after a period.
- Every tool call, allowed or not, is in the audit log under `ai.tools`; the privacy
  dashboard lists the tools with when each was last called and its approval.

## 7. Evaluation

`crates/spellbar-builtins/evals` holds the task suites: `writing` (the writing tools:
corrections, rewrites, summaries, explanations), `translation` (with the JSON Schema Translate
sends) and `tools` (Spellbar's own tools and three plugin tools; the right tool with the right
arguments, or none). Each task's prompt is built by the app's own code (the writing tool's
instruction, the translation prompt, the Quick AI question), so a prompt template change is
measured as shipped. Checks are rules: text contained or not, word counts, a value at a JSON
pointer, the first tool call's name and arguments, no tool call.

`pnpm ai:eval --model <file.gguf>` builds the sidecar and the `spellbar-ai-eval` runner and runs
every suite on the sidecar (`--provider` runs an external provider instead, `--suite` picks
suites, `--json` writes the report). It prints each suite's pass rate, mean time per answer and
tokens per second, then every failed task with why; `--min-pass-rate` makes it exit with 1
below a rate. The answers use temperature 0 and a fixed seed. CI runs it only when started by
hand (the AI evaluation workflow, with a model URL), keeping the report as an artifact; it
never gates a pull request. The harness itself is tested with a scripted model and, end to
end, with the tiny random-weights model on the real sidecar.

Planned: thresholds per suite that a model must pass on the reference hardware tiers before
it ships, and suites for summaries and chat.

## 8. Testing

- `spellbar-ai` tests the protocol, context fitting, downloads (resume, checksum, disk space),
  the manifest rules and the chat store without a model.
- `spellbar-ai-host` generates a tiny llama GGUF with random weights (`cargo run -p
  spellbar-ai-host --example tiny-model -- tiny.gguf`) and runs real llama.cpp inference on it,
  plus crash, idle and cancel tests with a scripted model (`*.scripted.json`, only with
  `SPELLBAR_AI_SCRIPTED` set). `SPELLBAR_AI_TEST_MODEL=/path/model.gguf` also runs a real model.
- `spellbar-mcp` tests the client over stdio against a test server, and over Streamable HTTP
  against a local server that answers in event streams with notifications and requests
  first, offers a GET stream, breaks a stream to be resumed with `Last-Event-ID` and ends a
  session.
- `spellbar-builtins` tests Quick AI, the writing tools and the user's commands with a fake
  assistant, the tool hub's policies and cards, Spellbar's tools over fake services and
  plugin tools against the broker; the desktop UI tests use mock backends.
