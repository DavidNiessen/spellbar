# Workflows

A workflow chains a **trigger** to **steps**: something starts it (a keyword in the bar, a
hotkey, a time, a file that lands in a folder, text you copy), and its steps run one after
the other, each getting the previous step's output. Steps run commands, scripts and the AI
model, transform text, and act: copy, paste, notify, open, write a file or show the result in
the bar.

Each workflow is a TOML file in the `workflows` folder of Spellbar's configuration folder.
Settings › Workflows edits the same files, and Spellbar picks up changes you make in a text
editor at once.

| Command | What it does |
| --- | --- |
| **Workflows** | Lists your workflows in the bar with their triggers, problems and last run; run, edit, stop, show the history or reveal the file |
| **Create Workflow** | Opens the editor on a new workflow |
| **Workflow Run History** | What your workflows did, run by run and step by step |

A workflow with a keyword or a hotkey is also a command in root search, found by its name and
its keyword, with its arguments typed inline. **Edit Workflow** (⌘E) opens it in the editor,
**Show Run History** (⌘Y) lists its runs.

## The editor

Settings › Workflows lists every workflow with its problems, its last run and a switch to turn
it off. **New Workflow** asks for a name and makes one with a keyword trigger and a first step.

The editor has the workflow's name, icon (an emoji or `glyph:name`), description and time
limit, then its triggers and its steps:

- **Add Trigger** and **Add Step** add one of the chosen kind; each card has a menu to change
  its kind without losing what you typed, and steps move up and down with the arrows.
- **Name, Condition and Errors** under each step gives it a label, an ID (so later steps can
  use its output), a time limit, a condition, and **Carry On When It Fails**.
- Problems appear on the trigger or step they concern as you type; a workflow with errors
  does not run.
- **Save** writes the file; **Undo Changes** goes back to it. **File** shows the file itself,
  to edit as text.

**Test Run** runs the workflow as the editor holds it, saved or not. Type what the trigger
would pass (the copied text, a file's path) and the keyword's arguments, then **Run Test**:
each step shows how long it took and what it gave, or why it failed. Commands, scripts, the AI
model and file writes run for real. Copy, paste, notifications, open and show are only listed
("Would copy …") unless you tick **Let Copy, Paste, Notify, Open and Show Happen**. **Stop**
ends a test that takes long. **Recent Runs** shows the workflow's last runs, test runs
included.

## Triggers

| Trigger | Starts the workflow | Settings |
| --- | --- | --- |
| Keyword in the Bar | from the bar | `keyword`: a word that finds it besides its name; `arguments`: up to three, typed inline, each with a `name`, a `placeholder` and `optional` |
| Hotkey | from any app | `hotkey`: such as `mod+shift+k`, where `mod` is ⌘ on macOS and Ctrl elsewhere |
| Schedule | at a time | one of `every` (`30m`, `2h`, one minute at least), `at` (`09:00`, with `days` such as `["mon", "fri"]`) or `cron` (five fields: minute, hour, day of month, month, day of week) |
| File | when a file in a folder is created, changed or removed | `folder`, `pattern` (such as `*.pdf`), `events`, `recursive` |
| Clipboard | when you copy text | `pattern`: a regular expression the text must match |

A workflow can have several triggers, and one without any still runs from the editor and the
**Workflows** command. Schedules run while Spellbar runs; when the computer wakes after a
time passed, the workflow runs once, however many times it missed. Clipboard triggers skip what clipboard history skips (passwords and
the apps excluded in Settings › Clipboard) and are not set off by the text the workflow
copies itself; they work with clipboard history off too. A hotkey that Settings › Commands
gives to a command stays with that command.

## Steps

| Step | Does | Main settings |
| --- | --- | --- |
| `command` | Runs a command of the bar, built-in or from an extension | `command`: its ID, as Settings › Commands shows it (such as `clipboard:history`); `action`; `arguments` |
| `script` | Runs a script file or a shell command line; its output is the step's output | `path` or `shell`; `arguments`; `input` goes to its standard input |
| `ai` | Asks the AI model | `prompt`, `system` (instructions), `preset` |
| `template` | Text with placeholders | `text` |
| `text` | A text operation | `op`: `trim`, `upper`, `lower`, `title`, `slug`, `sort-lines`, `unique-lines`, `reverse-lines`, `remove-empty-lines`, `count`, `url-encode`, `url-decode`, `base64-encode`, `base64-decode`, `json-pretty`, `json-minify`, `first-line`, `last-line` |
| `regex` | A regular expression | `pattern`, `mode` (`match`, `all`, `replace`, `split`, `test`), `replace` (with `$1`), `flags` (`i`, `m`, `s`, `x`) |
| `json` | Picks values out of JSON | `query`: such as `$.items[*].title` |
| `filter` | Keeps (or drops) the lines that match | `pattern`, `mode` (`keep`, `drop`) |
| `condition` | Goes on only when something holds | `condition`; `otherwise`: `stop` (quietly) or `fail` with a `message` |
| `copy`, `paste` | Copies, or pastes into the app in front | `text` |
| `notify` | A notification | `title`, `text` |
| `hud` | A short message | `text` |
| `open` | Opens a link, file or folder | `target` |
| `write-file` | Writes or appends to a file | `path`, `text`, `append` |
| `show` | Shows text in the bar | `title`, `text`, `view`: `detail` (Markdown) or `list` (a row per line, or a JSON item list as [list scripts](script-commands.md#json-lists-list) print) |

Text steps work on their `input`, which is the previous step's output when you leave it
empty; action steps act on their `text` or `target`, also the previous output when empty,
and pass their input on. Every step can have:

- `id`: later steps read its output as `{{steps.<id>}}` (`step1`, `step2`… when missing);
- `when`: a condition; when it does not hold, the step is skipped and passes its input on;
- `timeout`: such as `30s`;
- `continue-on-error = true`: a failure does not end the run, the step's output is empty.

A condition (`when` and `condition` steps) tests a `value` (the previous output when empty)
with an `op`: `not-empty` (the default), `empty`, `equals`, `contains`, `starts-with`,
`ends-with`, `matches` (a regular expression), `greater` or `less` (numbers), against an
`operand`, turned around with `negate = true`.

## Placeholders

Text settings are templates: `{{name}}` is replaced by a value, and `\{{` writes `{{`.

| Placeholder | Value |
| --- | --- |
| `{{input}}`, `{{output}}` | the previous step's output (the trigger's input for the first step) |
| `{{steps.<id>}}` | a step's output |
| `{{arguments.<name>}}`, `{{arguments.1}}` | an argument of the keyword trigger |
| `{{trigger.type}}` | `keyword`, `hotkey`, `schedule`, `file` or `clipboard`; empty when run by hand |
| `{{trigger.text}}` | the copied text or the arguments, as the workflow started |
| `{{trigger.path}}`, `{{trigger.event}}` | for file triggers: the file and `created`, `changed` or `removed` |
| `{{workflow.name}}`, `{{workflow.id}}` | the workflow |
| `{{clipboard}}` | the clipboard's text |
| `{{date}}`, `{{time}}`, `{{now}}` | today (`2026-12-12`), the time (`09:30`), and both with the time zone in ISO 8601 |

Filters change a value: `{{input | trim | upper}}`. They are `trim`, `upper`, `lower`,
`first-line`, `last-line`, `json` (a JSON string), `url` (percent-encoded), `shell` (quoted for
a shell command line), `default:"text"` (when empty) and `truncate:100`. Use `| shell` when a
value goes into a `shell` step's command line; better still, pass it as `input` or in
`arguments`, which need no quoting.

## The file

```toml
#:schema https://davidniessen.github.io/spellbar/schemas/workflow.v1.json
name = "Translate to German"
description = "Ask the AI model for a German version of the text"
icon = "🌍"

[[triggers]]
type = "keyword"
keyword = "translate"
arguments = [{ name = "text", placeholder = "Text, or nothing for the clipboard", optional = true }]

[[steps]]
type = "template"
text = "{{arguments.text}}"

[[steps]]
type = "template"
text = "{{clipboard}}"
when = { value = "{{arguments.text}}", op = "empty" }

[[steps]]
type = "ai"
id = "german"
system = "You translate text into German. Answer with the translation only."
prompt = "{{input}}"

[[steps]]
type = "show"
title = "German"
text = "{{steps.german}}"
```

The file name without `.toml` is the workflow's ID. `enabled = false` turns a workflow off,
and `timeout` (five minutes by default) limits a whole run. The JSON Schema in
`schemas/workflow.v1.json` describes every setting; editors that read the `#:schema` line
check the file as you type. `examples/workflows/` in the repository has more: cleaning
tracking parameters from copied links, standup notes from yesterday's commits, collecting
downloaded invoices, and listing the titles in copied JSON.

## Runs

A workflow that shows something in the bar opens the bar and follows the run step by step;
**Stop** ends it and **Run Again** starts over. Other workflows run in the background: a
failure shows in the HUD with the step that failed. The **Workflows** command marks
workflows that are running and stops them.

Every run is kept in the run history (`workflow-runs.jsonl` in the data folder, the 500
newest): when it ran, what started it, how long it took, how it ended, and for each step its
status, duration, how many characters it gave and what it acted on (the command, script,
file or link). The text itself is never kept. Clear it per workflow in the editor, or all of
it from the **Workflow Run History** command.

## Safety

Workflows run with your permissions, like [script commands](script-commands.md): scripts and
shell lines run outside any sandbox, and file steps write where you tell them. Commands from
extensions keep the permissions you gave the extension: a workflow cannot do more through
them than the extension may. Each command, script, AI, clipboard, file and open step of a run is recorded in
the audit log under `workflow:<id>`, which the privacy dashboard in Settings › Privacy shows
next to the extensions' entries. An AI step uses the provider you chose for AI commands in
Settings › AI, which may be an external one.
