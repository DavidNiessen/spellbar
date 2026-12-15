# Privacy and permissions

Spellbar has no server, no account and no telemetry. What you search, copy, type and ask
stays on your computer. Network access happens only for things you turn on, and each is
visible.

## What goes online, and when

| What | When |
| --- | --- |
| AI models | when you choose to download one, from this project's GitHub releases |
| The dictionary (outside macOS) | when you accept the one-time download |
| The store | when you open it, add or refresh a marketplace, or install |
| Plugins | only to the hosts their manifest declares, after you allowed it |
| Updates | when update checks are on |

## Plugin permissions

A plugin declares in its manifest what it may do beyond showing views and keeping its own
data: talk to certain websites, read or write certain files, read the clipboard, run listed
programs, read the selected text, and so on. Spellbar enforces it: a plugin cannot do more
than it declared, whatever its code tries.

- The install dialog lists every permission, with a warning for broad ones.
- The first time a command uses a permission, the bar asks: **Don't Allow**, **Always Allow**
  or **Allow Once**. Background work never asks; it waits until you decided.
- An update that wants more asks again before it installs.
- Settings › Extensions shows each plugin's permissions; revoke any at any time.

Plugins run in a sandbox with limits on memory and time, separate from each other and from
Spellbar.

## The privacy dashboard

**Settings › Privacy**, or **Privacy Dashboard** in root search, shows:

- per plugin, what it declares beside what you granted, and when each permission was last
  used;
- the audit log of every decision, filtered by plugin, permission and period, exportable as
  JSON. Web requests show the method, host, status and size, never their content. Requests
  that repeat within an hour, such as a widget's polling, are one row that says how often
  they came and until when. The
  commands, scripts, AI requests, clipboard writes, files and links of
  [workflow](workflows.md) runs are there too, under `workflow:<id>`;
- what each plugin stores, and its schedule of background runs;
- actions to revoke a permission, clear a plugin's data, or turn a plugin off;
- Spellbar's own data: clipboard history, the file index, the content index (the text read
  from your files and images), what ranking learned (including
  what it learned per app, web site and repository for [context](the-bar.md#context)),
  search history and remembered arguments, each with its size and a way to clear it.

Nothing on the dashboard leaves your computer.

## Your data at rest

The clipboard history is encrypted on disk with a key in your system's credential store,
including the text read from copied images. The content index is not encrypted: it holds text
from files that are on your disk anyway, in Spellbar's data folder, and turning it off deletes
it.
The workflow run history (`workflow-runs.jsonl`) keeps how each run and step went, never
the text a workflow handled.
Passwords that plugins ask for, and the API keys of AI providers, are kept in the credential
store too. On a Linux system without a keyring (no Secret Service), they are stored in an
encrypted file in the data folder instead, with its key in a file only you can read, the way
the clipboard history's key is kept there; Settings says so beside those fields. See
[Settings](settings.md#where-files-live) for where everything is.
