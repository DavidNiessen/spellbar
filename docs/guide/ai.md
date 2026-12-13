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
regenerates it and ⌘. stops it.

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

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `[ai] model` | best installed | the model to use |
| `[ai] context-length` | 8192 | how much text the model sees at once, in tokens |
| `[ai] threads`, `gpu` | automatic, on | processor threads; use the graphics processor where supported |
| `[ai] idle-minutes` | 5 | free the model's memory after this many idle minutes |
| `[ai] memory-limit-gb` | 80 % of memory | never load a model that needs more |

Speed depends on your hardware; Settings › AI shows each answer's tokens per second.

## Privacy

Prompts, attachments and answers stay on your computer. Spellbar connects to the internet for
AI only to download a model you chose, from this project's GitHub releases.

Coming next: plugins that offer tools to the model, local MCP servers, translation from root
search and saved presets.
