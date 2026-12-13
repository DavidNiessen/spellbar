# On-device AI

Spellbar runs a language model on your computer. Ask questions, chat, and rewrite text without
an account, without usage limits and without your prompts leaving the machine.

## Getting a model

Settings › AI lists the models published with Spellbar's releases, with their size, licence
and how much memory they need, and recommends the largest that fits your computer:

| Model | Size | For |
| --- | --- | --- |
| Compact (`chat-small`) | about 1.3 GB | most laptops with 8 GB of memory |
| Mini (`chat-mini`) | about 0.5 GB | computers with 4 GB |

Downloads resume after an interruption and are checked against their SHA-256 before use. The
first-run setup can start the download for you. Delete a model in the same place to free the
space.

## Quick AI

Type a question in the bar and press **Tab**. The answer streams into the bar as formatted
text. ↵ (or ⌘J) continues the conversation in the chat window, ⌘↵ copies the answer, ⌘R
regenerates it and ⌘. stops it. An answer from a preset's **Ask …** command continues in a
chat with that preset, so its instructions, model, temperature and tools stay.

## Chat

**AI Chat** opens a window with your conversations: search them by title and content, rename,
delete, regenerate, copy and stop. Give a chat its own instructions (⌘I), and attach the
clipboard (⌘⇧V) or the text you had selected when you opened it from the bar. Answers render
Markdown with tables and code.

Chats are kept in a local database. Turn keeping them off with `[ai] keep-chats = false` (they
stay until Spellbar quits), or delete them in Settings › AI.

## AI commands

Built-in writing tools work on the text you selected in any app: **Fix Spelling and Grammar**,
**Improve Writing**, **Make Shorter**, **Make Longer**, **Change Tone**, **Summarize**,
**Explain** and **Translate**. Rewrites show what changed word by word, and ↵ replaces your
selection with the result.

Write your own in Settings › AI or in `ai-commands.toml`: a prompt with
[placeholders](snippets.md#placeholders) such as `{selection}`, `{clipboard}` or
`{argument name="Tone" options="friendly,formal"}`, optional instructions for the model, and
where the answer goes: shown in the bar, copied, or pasted over the selection. Each becomes a
command in root search.

## Translation

Type `translate good morning to German` in the bar, run **Translate** with the text, or
select text in any app and run **Translate Selection**. The translation streams into the bar
with the language it was written in; copy it, paste it or replace the selection.

**Translator** opens a window with two panes: the text on the left (the text you had
selected when you opened it, or type and paste) and its translation on the right, a moment
after you stop typing. The source language is detected and shown, or pick it yourself. The
language you translate into is remembered (`[ai] translate-to`). **Swap Languages** (⌘⇧S)
swaps both the languages and the texts; **Copy** (⌘⇧C) copies the translation and **Paste**
(⌘↵) pastes it into the app you were in. From a translation in the bar, **Open in
Translator** (⌘T) takes the text there.

## Presets and providers

Presets (Settings › AI › Presets, or `ai-presets.json`) are named assistants with their own
instructions, model or provider, temperature and tools: each is an **Ask …** command in the
bar and a choice in the chat window.

Providers (Settings › AI › Providers, or `ai-providers.json`) let a feature answer with
another model: a service compatible with the OpenAI or Anthropic API, or Ollama and LM
Studio on your computer. Every feature (Chat, Quick AI, AI Commands, Translate, and
Extensions for plugins that ask the model) uses the on-device model until you pick a provider
for it; Settings › AI then asks for a model download only for the features still on the
device. Edits to both files apply at once, without a restart.

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `[ai] model` | best installed | the model to use |
| `[ai] context-length` | 8192 | how much text the model sees at once, in tokens |
| `[ai] threads`, `gpu` | automatic, on | processor threads; use the graphics processor where supported |
| `[ai] idle-minutes` | 5 | free the model's memory after this many idle minutes |
| `[ai] memory-limit-gb` | 80 % of memory | never load a model that needs more |
| `[ai] translate-to` | the system's language | the language Translate and the Translator write |

Speed depends on your hardware; Settings › AI shows each answer's tokens per second.

## Privacy

Prompts, attachments and answers stay on your computer unless you pick a provider off your
computer for a feature: Settings › AI and the windows say when text leaves it, and each
request is in the privacy dashboard's audit log. Otherwise Spellbar connects to the internet
for AI only to download a model you chose, from this project's GitHub releases, and to reach
MCP servers you added.
