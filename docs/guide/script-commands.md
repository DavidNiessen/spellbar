# Script commands

Any script can become a Spellbar command. Put it in a script folder, add a few comment lines
at the top that describe it, and it shows up in root search like any other command: with a
title, an icon, up to three inline arguments, and a choice of what happens with its output.

```bash
#!/bin/bash

# @spellbar.schemaVersion 1
# @spellbar.title Open Pull Requests
# @spellbar.mode full
# @spellbar.icon 🔀
# @spellbar.packageName Developer Tools
# @spellbar.argument1 { "type": "text", "placeholder": "Repository", "optional": true }

gh pr list --repo "${1:-spellbar/spellbar}"
```

## Where scripts live

- The **scripts folder** in Spellbar's config folder. It is created on the first start with an
  example, `hello-world.sh` (`hello-world.ps1` on Windows). Open it with
  **Open Script Commands Folder**.
- Any folder you add with **Add Script Directory**. The list is kept in `scripts.toml` next
  to the scripts folder, which you can also edit by hand:

  ```toml
  directories = [
      "~/bin/spellbar",
      "~/work/team-scripts",
  ]
  ```

Spellbar reads the files directly in each folder, not in sub-folders, and skips hidden files.
A file is a script command when one of its first 64 lines holds an `@spellbar.` key. Adding,
changing, renaming or removing a script takes effect right away, and so does saving
`scripts.toml`. Scripts written when Spellbar was called Glinto, with `@glinto.` keys, keep
working; Spellbar shows a warning that asks you to rename the keys.

**Create Script Command** writes a new script from a template (Bash, Python, Node.js,
PowerShell, and AppleScript on macOS) into the scripts folder and opens it in your text
editor. **Manage Script Commands** lists every script with its settings, the folders, and
anything that needs fixing.

## The header

Keys go in comment lines near the top of the file, in whatever comment syntax the language
uses: `#`, `//`, `--`, `;`, `%`, `'`, `REM` or `::` lines, or lines inside `<# … #>` and
`/* … */` blocks. Each line holds one key and its value:

```text
# @spellbar.<key> <value>
```

| Key | Required | Value |
| --- | --- | --- |
| `schemaVersion` | yes | `1` |
| `title` | yes | The command's name in search. |
| `mode` | no | `full` (default), `compact`, `silent` or `inline`; see below. `list`, `dmenu` and `jsonrpc` turn the script into a list in the bar; see [Lists and choices](#lists-and-choices). |
| `filter` | no | For `list` scripts: `spellbar` (default) to let Spellbar filter the items, `script` to run the script again for every query. |
| `packageName` | no | A group name shown under the title, such as `Developer Tools`. |
| `description` | no | What the script does. Shown when it asks for confirmation. |
| `icon` | no | An emoji (`🚀`), a glyph name (`terminal` or `glyph:terminal`), or a PNG image (SVG on Linux) by path, relative to the script or starting with `~`. Icons are never downloaded: a URL is ignored. |
| `argument1`, `argument2`, `argument3` | no | An inline argument, as JSON; see below. |
| `refreshTime` | no | For inline scripts: how often to run, such as `30s`, `5m`, `1h` or `1d`. At least 10 seconds. |
| `needsConfirmation` | no | `true` to ask before every run. |
| `currentDirectoryPath` | no | The folder the script runs in, absolute, relative to the script, or starting with `~`. By default the script's own folder. |
| `keywords` | no | More words to find the command by: `a, b` or `["a", "b"]`. |
| `author` | no | Who wrote the script. |
| `authorURL` | no | A web or mail link for the author. |

Keys are matched without regard to case. Mistakes never stop the other scripts from
loading: a missing title or schema version, an unknown mode or an invalid argument is an
**error**, and the script shows in search with an *Error* tag and a **Show Problems**
action until you fix it. Smaller mistakes (an unknown key, an invalid refresh time) are
**warnings**: the setting is ignored and Manage Script Commands lists them.

## Arguments

Up to three arguments are filled in the search bar, next to the query, like the arguments
of built-in commands. They reach the script as `$1`, `$2` and `$3` (in PowerShell `$args`
or a `param` block, in Python `sys.argv`). An optional argument left empty is passed as an
empty string, so positions never shift.

```text
# @spellbar.argument1 { "type": "text", "placeholder": "Query", "percentEncoded": true }
# @spellbar.argument2 { "type": "dropdown", "placeholder": "Site", "data": [{ "title": "Docs", "value": "docs" }, { "title": "Forum", "value": "forum" }] }
# @spellbar.argument3 { "type": "password", "placeholder": "Token", "optional": true }
```

| Field | Meaning |
| --- | --- |
| `type` | `text`, `password` (masked, never remembered) or `dropdown`. |
| `placeholder` | Shown in the empty field. Defaults to "Argument N". |
| `optional` | `true` if the script also runs without a value. |
| `percentEncoded` | `true` to percent-encode the value, for scripts that put it into a URL. |
| `data` | The choices of a dropdown: `[{ "title": "…", "value": "…" }]`. |

Spellbar remembers the values a command last ran with (except passwords) and fills them in
the next time.

## Output modes

| Mode | What happens |
| --- | --- |
| `full` | The bar shows the output as it arrives, in a monospace view with the status and duration. **Stop Script** ends it, **Run Again** starts over, **Copy Output** copies everything. Leaving the view stops the script. |
| `compact` | The bar closes and the script runs in the background. When it ends, the HUD shows the last line it printed, or the last line of its error output if it failed. |
| `silent` | Like `compact`, but the HUD only appears when the script fails. |
| `inline` | The first line of output becomes the command's subtitle in search. With `refreshTime` the script runs again at that interval while Spellbar runs; without it, when it is loaded or changed and when you run it. Inline scripts take no arguments and may run for 10 seconds. |

Scripts of these modes can also be run with **Run and Show Output** (⌘↵ or Ctrl+↵) to see
what they print, which helps when writing them.

A script **fails** when it exits with a code other than 0. Colours and other terminal escape
sequences are removed from the output, and progress lines that redraw themselves with a
carriage return show their last state. Up to 2 MB of output is kept per run; the view shows
the last 2,000 lines.

An inline script that fails shows the error as its subtitle with a *Failed* tag and is tried
again after twice its interval, then four times, and so on up to an hour. After five
failures in a row it is no longer run on its own (*Refresh Paused*) until you run it or
change the file.

## Lists and choices

Three more modes show what a script prints as a list in the bar, so scripts written for
other tools work with a header added. Every run gets `SPELLBAR_ADAPTER` (`list`, `dmenu` or
`jsonrpc`) in its environment, and the command's arguments come first, as with every script.
The examples in `examples/scripts/` of the repository show each one.

### JSON lists (`list`)

The script prints a JSON item list. Spellbar shows the items and filters them as you type:

```bash
#!/bin/bash
# @spellbar.schemaVersion 1
# @spellbar.title Open Pull Requests
# @spellbar.mode list
gh pr list --json number,title,url \
  --jq '{items: map({title, subtitle: "#\(.number)", url, arg: (.number|tostring)})}'
```

```json
{
  "placeholder": "Search pull requests",
  "empty": "Nothing open",
  "items": [
    {
      "title": "Fix the build",
      "subtitle": "#42",
      "arg": "42",
      "url": "https://github.com/acme/app/pull/42",
      "icon": "🔀",
      "keywords": ["ci"],
      "accessory": "today",
      "detail": "Markdown shown beside the list",
      "actions": [{ "title": "Merge", "type": "run", "value": "merge 42", "shortcut": "mod+m" }]
    }
  ]
}
```

Only `title` is needed; a plain array of items, or of strings, works too. An item with a
`url` opens it on ↵, one with a `path` opens the file or folder and can be revealed, and
every item can be copied and pasted (⌘⇧↵). `actions` replace those: each has a `title`, a
`type` (`copy`, `paste`, `open`, `reveal` or `run`), a `value` (the item's `arg` when
missing) and an optional `shortcut`. The first action is ↵.

A `run` action hands the item back: the script runs again with `SPELLBAR_ACTION=run`,
`SPELLBAR_ARG` set to the value, and the value as its last argument. If it prints nothing,
the bar closes; if it prints another item list, that list opens; anything else is shown in
the HUD.

With `@spellbar.filter script`, the script runs again for every query, with the text in
`SPELLBAR_QUERY` and as its last argument, and Spellbar shows its items as they are. Use it
for searches the script does better itself, such as an API or `find`.

### Choices, dmenu style (`dmenu`)

The script prints one choice per line. When you pick one, it runs again with the choice in
`SPELLBAR_CHOICE`, as its last argument and on standard input, so a script that reads the
choice from a dmenu-like program works with a small change:

```bash
#!/bin/bash
# @spellbar.schemaVersion 1
# @spellbar.title Switch Branch
# @spellbar.mode dmenu
if [ -z "$SPELLBAR_CHOICE" ]; then git branch --format='%(refname:short)'; exit; fi
git switch "$SPELLBAR_CHOICE" && echo "On $SPELLBAR_CHOICE"
```

Nothing printed closes the bar, one line is shown in the HUD, and several lines are the next
choices. Scripts that run outside Spellbar can use `spellbar choose` the other way round:
it shows lines from standard input in the bar and prints the one you pick (see
[choosing from a list](deep-links.md#choosing-from-a-list)).

### Long-running scripts (`jsonrpc`)

A `jsonrpc` script starts when the command opens and keeps running while its list is shown,
so it can hold a connection or a cache. Spellbar and the script exchange JSON-RPC 2.0
messages, one JSON object per line on its standard input and output:

| Spellbar asks | With | The script answers |
| --- | --- | --- |
| `initialize` | `protocolVersion` (1), `arguments` | optionally `{ "title", "placeholder" }` |
| `query` | `query`, `arguments` | a JSON item list, as above; asked again as you type |
| `action` | `item` (`id`, `title`, `arg`), `action` (its title), `value`, `query` | what to do next, below |
| `shutdown` | (a notification) | nothing; exit |

An action answer has a `type`: `close`, `hud` (with `message`), `toast` (`message`, and
`style` `failure` for a failure), `copy` or `paste` (`text`), `open` (`target`), `refresh`
(ask `query` again), `query` (replace the search text with `query`, such as `""` to clear
it after adding what was typed), `items` (a new list, which opens as the next view), `detail`
(`markdown`) or anything else to keep the list as it is. The script can send `refresh` on its
own to update the list, and `log` (`{ "message": "…" }`) to write to Spellbar's log. When the
list closes, Spellbar sends `shutdown`, closes standard input and stops the script a second
later. Lines that are not JSON are ignored; if the script ends early, the list says why with
the end of its error output. `examples/scripts/todo-server.py` is a complete example.

The [extensions specification](../spec/extensions.md#8-protocol-adapters-ext-9) describes
these protocols in full.

## How scripts run

Scripts run with your permissions, outside any sandbox, so Spellbar only runs them when you
run them, apart from inline scripts, which you put in your folders to be run. Use
`needsConfirmation` for scripts with consequences.

**macOS and Linux.** The file runs itself, so its first line picks the interpreter
(`#!/bin/bash`, `#!/usr/bin/env python3`). It needs permission to run: Spellbar offers
**Make Executable** (the same as `chmod +x`) when it lacks it. Applications started from
the Dock or a desktop launcher get a minimal `PATH`, so Spellbar asks your login shell for
yours once at start, and scripts find the same programs as in your terminal. Each script
runs in a process group of its own: stopping it also stops what it started.

**Windows.** The extension picks the program, and the script runs without a console
window:

| Extension | Runs with |
| --- | --- |
| `.ps1` | `powershell -NoProfile -ExecutionPolicy Bypass -File` |
| `.bat`, `.cmd` | `cmd /C` |
| `.py` | the `py` launcher, else `python` |
| `.js`, `.mjs`, `.cjs` | `node` |
| `.sh` | Git Bash, from Git for Windows |
| `.exe` | itself |

Stopping a script ends everything it started.

Standard input is empty, except for the choice of a `dmenu` script and the messages of a
`jsonrpc` script. The environment is Spellbar's, with the `PATH` described above.
**Edit Script** opens the file in your text editor, never running it.
