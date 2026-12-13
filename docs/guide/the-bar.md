# The bar

The bar is Spellbar's main window. Press the hotkey (⌥Space unless you chose another), type,
and press ↵. Press the hotkey again or Esc to hide it. It opens on the screen with the mouse
pointer, horizontally centred, near the top.

## Root search

The first screen searches everything at once: applications, commands, files, settings
pages, quicklinks, snippets, system commands, bookmarks and what plugins add. Results come in
sections in a fixed order, so the list never jumps while you type. When one result is clearly
better than the first section's, it is lifted into a **Top Result** section.

Matching is forgiving but not random: letters must start words or stay together, so `chrm`
finds Chrome and `vsc` finds Visual Studio Code, while letters scattered across a sentence do
not match.

With nothing typed, the bar shows your **favorites**, **recent** items and the
[widget row](widgets.md).

### Ranking that learns

Spellbar remembers what you pick for what you typed. Typing `te` and choosing Terminal makes
Terminal first for `te`, without changing what `tex` finds. Exact aliases always win.

## Answers

Some queries are answered right in the list, without opening anything:

- math, units, dates, time zones and timestamps ([calculator](calculator.md));
- colors such as `#ff8800` or `oklch(70% 0.1 200)` ([color tools](utilities.md#colors));
- `define serendipity` ([dictionary](utilities.md#dictionary));
- `timer 10m tea` ([timers](utilities.md#timers)).

↵ copies an answer and ⌘↵ pastes it into the app you were using.

## Actions

Every result has actions. ↵ runs the first, ⌘↵ the second, and **⌘K** opens the action
panel with all of them, searchable, with their shortcuts. Actions use the same shortcuts
everywhere: ⌘O opens, ⌘⇧O reveals in the file manager, ⌘E edits, ⌘D duplicates, Ctrl+X
deletes.

## Favorites, aliases and hotkeys

From any result's action panel:

- **Add to Favorites** (⌘⇧A) pins it to the empty bar; **Move Up / Down in Favorites**
  (⌘⌥↑ / ⌘⌥↓) orders them. ⌘1 to ⌘9 run the first nine.
- **Set Alias…** gives it a short name. Typing the alias puts it first.
- **Set Hotkey…** records a global shortcut that runs it from anywhere. For an application,
  choose whether the hotkey only opens it or also hides it when it is in front. Spellbar tells
  you when a shortcut is already taken.

All of them are kept in `commands.toml` and listed in Settings › Commands, where you can also
turn a command off so it leaves root search.

## Arguments

Some commands take arguments: a search engine takes the query, a quicklink its words, a
script its parameters. Select the command and fields appear in the search bar (up to three);
Tab moves between them and ↵ runs it. Spellbar remembers the last values.

## Fallbacks

When you type something, the end of the list offers to use it with **fallback commands**:
search the web, search files, ask AI, or any command that takes text. Choose and order them in
Settings › Fallback Commands.

## Scopes

Start a query with a scope keyword and a space to search only one source:

| Keyword | Searches |
| --- | --- |
| `a` | applications |
| `f` | files |
| `fc` | file contents |
| `c` | clipboard history |
| `e` | emoji |
| `s` | snippets |
| `q` | quicklinks |
| `b` | bookmarks |
| `os` | system settings |
| `cmd` | commands |
| `>` | run a program or shell command |

The keyword becomes a chip in the search field. With nothing typed, Tab goes through the
scopes; Backspace on an empty field removes the chip. Change the keywords, or turn a scope off,
in the `[scopes]` table of `commands.toml`.

## Views and going back

Commands such as Clipboard History or Search Files open a view on the bar. Esc goes back one
step (it first closes the action panel and clears the search text), and ⌘Esc or Shift+Esc goes
back to root search. If you hide the bar in a view and come back within 90 seconds, it opens
where you left it; change the delay in `settings.toml` (`[bar] pop-to-root-after`).

## Ask AI

Tab on a plain query asks the on-device model; see [On-device AI](ai.md).
