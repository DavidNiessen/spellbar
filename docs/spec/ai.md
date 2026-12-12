# On-device AI

Status: draft · Last updated: 2026-12-11

## 1. Goals

- Useful AI with no account, no server and no usage limits.
- Runs acceptably on a 2020-era laptop with 8 GB RAM; scales up on better hardware.
- Never loaded unless used; never keeps memory when idle.
- Reliable tool calls into plugins, gated by the same capability broker as everything else.

## 2. Runtime

- `spellbar-ai` is a sidecar process wrapping llama.cpp (`llama-cpp-2`).
- Backends: Metal on macOS; Vulkan with CPU fallback on Windows and Linux. CUDA is an optional
  separate download for NVIDIA users.
- Started on the first AI request, exits after 5 idle minutes (configurable). The main process
  streams tokens to the requesting window over IPC.
- Structured output uses llama.cpp grammars generated from JSON schemas, so tool calls are
  always valid JSON for the declared input type.
- Embeddings (semantic file search, tool routing) use a small embedding model in the same
  sidecar.

## 3. Models

Models are published as assets on dedicated GitHub releases of this repository
(`models-<YYYY.MM>` tags), described by `models/manifest.json`:

```jsonc
{
  "models": [
    {
      "id": "chat-small",
      "title": "Compact (recommended for 8 GB RAM)",
      "family": "Qwen3.5 2B Instruct",
      "license": "Apache-2.0",
      "quantization": "Q4_K_M",
      "contextLength": 32768,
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
| Chat, compact | Qwen3.5 2B Instruct, Q4 | ~1.5 GB | Default for 8 GB machines. |
| Chat, standard | Qwen3.5 4B Instruct, Q4 | ~2.7 GB | Default for 16 GB+; sharded because release assets are limited to 2 GiB each. |
| Router | Qwen3.5 0.8B, Q4 | ~0.6 GB | Optional: routes queries to tools quickly. |
| Embeddings | A small permissively licensed embedding model | 30–150 MB | Used for semantic search and tool selection. |
| Speech | A small Whisper-family model | ~150 MB | Dictation (AI-8). |

Rules for any model we publish:

- Licence must allow redistribution (Apache-2.0, MIT or equivalent); the licence file is
  published next to the model and shown in the app before download.
- The final choice is made by the evaluation suite (section 7), not by leaderboard numbers.
- Every file has a SHA-256 in the manifest; downloads are resumable and verified before use.
- Large files are split with llama.cpp's GGUF split format, which loads natively.

## 4. Features

| ID | Feature | Behaviour |
| --- | --- | --- |
| AI-2 | Quick AI | Tab on a root query sends it to the model; the answer streams into a Detail view; ⌘↵ copies, ⌘J continues in chat. |
| AI-3 | Chat | Separate window: sidebar history with full-text search, pin, rename, branch from any message, attachments (files, clipboard items, selected text, notes, screenshots), `@` to mention plugins whose tools to use, Markdown with code highlighting and tables. Stored locally in SQLite. |
| AI-4 | AI commands | Prompt templates with the shared placeholders; output in a view, copied, pasted, or replacing the selection with a reviewable diff. |
| AI-5 | Tools | Plugin tools are typed functions. The model sees a short list (selected by embeddings for the current request), calls them with schema-valid input, and the broker checks capabilities. Tools marked `confirm` show a confirmation card first. |
| AI-6 | MCP | Client for local MCP servers over stdio; optional server on `127.0.0.1` exposing selected tools to other local agents, protected by a per-client token. |
| AI-7 | Other providers | Optional OpenAI-compatible endpoint (for example a local inference server on the network). Off by default. Requests are shown in the privacy dashboard. |
| AI-9 | Translation | Two-pane translator and inline "… in French" in root search, using the chat model. |

## 5. Hardware handling

On first use, the model manager:

1. Detects RAM, GPU and VRAM, and supported backends.
2. Recommends a model and shows download size, disk use and expected speed.
3. Runs a 10-second benchmark after download and stores tokens per second; if it's too slow,
   suggests the smaller model.

## 6. Privacy

- Prompts, attachments and answers never leave the machine unless the user configured an
  external provider (AI-7).
- Chat history can be disabled or auto-deleted after a period.
- The privacy dashboard lists every AI request and every tool call.

## 7. Evaluation

`crates/spellbar-ai/evals` holds task suites (writing fixes, summaries, tool calling with
realistic plugin tool sets, translation). They run against every model candidate and every
prompt template change and report quality and latency. A model ships only if it passes the
thresholds on the reference hardware tiers.
