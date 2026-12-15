# Snippets

A snippet is text you use often: a reply, an address, a code block. Paste it from the bar, or
type its **keyword** in any app and Spellbar replaces the keyword with the text.

## Creating snippets

**Create Snippet** asks for a name, the text, an optional keyword and a collection.
**Search Snippets** (or the `s` scope) lists them with a preview; ↵ pastes, ⌘↵ copies, ⌘E edits.
Snippets live in `snippets.toml`, which you can also edit by hand; Spellbar keeps your
comments and order.

**Settings › Snippets** lists them with a search field. Click one to change its name, keyword
or text, or **New Snippet** to add one; the form explains the placeholders and says what to
fix (an empty name, a keyword another snippet uses, a placeholder that is not closed) before
anything is saved, and **Delete Snippet…** removes it. **File** shows `snippets.toml` as it
is, comments and all, to edit it in place; it is saved only when it can be read.

## Keywords

When you type a keyword in another app, Spellbar removes it and inserts the snippet. Choose
whether it expands immediately or once you type a space, punctuation, ↵ or Tab after it. The
longest matching keyword wins, and a keyword that starts with a letter only matches at the
start of a word, so `addr` does not fire inside `mailaddr`.

Keywords never expand in Spellbar's own windows, in password managers or in apps you list
under `[expansion] exclude-apps` in `snippets.toml` (the **File** view of Settings ›
Snippets). On macOS expansion needs the Input Monitoring and Accessibility
permissions.

## Placeholders

Snippets, quicklinks and AI commands share these placeholders:

| Placeholder | Becomes |
| --- | --- |
| `{clipboard}` | the clipboard's text; `offset=1` is the clip before |
| `{selection}` | the text selected in the app you were using |
| `{date}`, `{time}`, `{datetime}`, `{day}` | now; `format=` a style (`short`, `medium`, `long`, `full`, `iso`) or a pattern such as `"yyyy-MM-dd"`, and `offset=+1d` |
| `{cursor}` | nothing; marks where the cursor ends up |
| `{argument}` | a value Spellbar asks for; `name`, `default`, `options="a,b"` |
| `{uuid}` | a new random UUID |
| `{random}` | a whole number from `min` to `max` (1 to 100), or one of `from="a,b,c"` |
| `{snippet name=…}` | another snippet's text, itself expanded |
| `{calculator expression="…"}` | the calculator's answer |

For example `{date format="EEEE, d MMMM" offset=+1d}` is tomorrow, written out. Anything in
braces that is not a known placeholder, such as code or JSON, stays as it is; `\{date}`
writes `{date}` literally.

Modifiers transform a value: `{clipboard | uppercase}`, `lowercase`, `trim`,
`percent-encode`, `json-stringify`. A snippet with arguments that have no default opens the
bar with a small form before it is inserted.

## Import and export

Import reads a JSON list of `{ "name", "text", "keyword" }` objects or another snippets file;
duplicates are skipped and keywords already in use dropped. Export writes the same JSON.
