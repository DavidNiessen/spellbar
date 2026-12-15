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

With nothing typed, the bar shows your **favorites**, what you usually pick in the app in
front (**Suggested**, see below), **recent** items and the [widget row](widgets.md).

### Ranking that learns

Spellbar remembers what you pick for what you typed. Typing `te` and choosing Terminal makes
Terminal first for `te`, without changing what `tex` finds. Exact aliases always win.

### Context

Spellbar also learns *where* you pick things: in which app, on which web site, in which git
repository, and whether text was selected. In your editor, the commands you use there come
first; on a web site, the ones you use with it. Once you have picked something twice in the
same place, the empty bar suggests it there, under a heading that says why, such as
**Suggested in Visual Studio Code** or **Suggested in the spellbar repository**.

- **The app** is the one in front when you open the bar.
- **The web site** is told from the title of the browser window, matched against the browser
  history Spellbar reads for [bookmarks and history](web-and-people.md). Nothing is asked of
  the browser, so a page that is not in the history yet (or a private window) is not
  recognised.
- **The repository** is told from the window title, which editors and terminals usually fill
  with the folder you work in, matched against the projects found in your
  [project folders](developer-tools.md).
- **Selected text** counts only as "something is selected"; the text itself is not kept.

All of it stays on your computer, in the same database as the rest of ranking, and fades like
the rest when unused. Turn it off in Settings › General › **Context Awareness**; that also
forgets what was learned. **Reset Ranking** (Settings › Advanced) and the privacy dashboard's
"what ranking learned" clear it too. Reading the selection needs the Accessibility permission
on macOS; on Wayland the app, window title and selection cannot be read, so context stays
empty there.

### Search history

With the search field empty, **↑** brings back what you searched before, newest first; keep
pressing ↑ to go further back and ↓ to come forward again (past the newest, the field empties).
Editing the text, or Esc, leaves the history. While a search from the history is shown, the
footer says which one it is ("Search History · 2 of 14"). When the widget row is shown, ↑ from
the first result enters the widget row first and the next ↑ starts the history.

Spellbar keeps the last 500 searches that you ran something from, on this computer, and ↑
reaches the newest 100 of them. Turn the history
off in Settings › General › **Search History**, which also forgets it; clear it any time from
the privacy dashboard.

### Quick Keys

When you keep typing several letters to find the same command (say `visual` for Visual
Studio Code, five times or more), Settings › Commands suggests a **quick key** for it: a short
alias such as `vsc`, made from the title's initials or first letters and chosen so it does not
clash with another alias or a scope keyword. Press **Use** to keep it (edit it first if you
like) or **Dismiss** to stop the suggestion. Accepted keys are ordinary aliases in
`commands.toml`; a dismissed suggestion comes back only after **Reset Ranking**.

## Answers

Some queries are answered right in the list, without opening anything:

- math, units, dates, time zones and timestamps ([calculator](calculator.md));
- colors such as `#ff8800` or `oklch(70% 0.1 200)` ([color tools](utilities.md#colors));
- `define serendipity` ([dictionary](utilities.md#dictionary));
- `timer 10m tea` ([timers](utilities.md#timers));
- `focus 45m write the report` ([focus sessions](notes-and-focus.md#focus-sessions)).

↵ copies an answer and ⌘↵ pastes it into the app you were using.

## Actions

Every result has actions. ↵ runs the first, ⌘↵ the second, and **⌘K** opens the action
panel with all of them, searchable, with their shortcuts. Actions use the same shortcuts
everywhere: ⌘O opens, ⌘⇧F reveals in the file manager, ⌘E edits, ⌘D duplicates, Ctrl+X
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

When you type something, the end of the list offers to use it with **fallback commands**. Out
of the box that is **Search the Web**, then **Search Files**, which opens with the query; add
any command that takes text, such as an **Ask …** AI preset, a quicklink with an argument or a
script command, and choose their order in Settings › Fallback Commands. If you chose your own
order before Search Files was a fallback, your list stays as it was; add Search Files there
if you want it.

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
scopes; Backspace on an empty field turns the chip back into its keyword so you can change it,
and Esc removes it. Change the keywords, or turn a scope off,
in the `[scopes]` table of `commands.toml`.

## Size and compact mode

Settings › Appearance › **Bar** has three **interface sizes**, Default, Large and Larger,
which scale the whole bar, text and icons included. **Compact mode** shows only the search
field until there is something to show: the bar opens as a single line and grows to its
full height as soon as you type (or press ↓), and shrinks back when the field is empty again.
The change is animated unless you turned on Reduce Motion (or your system asks for less
motion). Both are kept in `settings.toml`:

```toml
[bar]
size = "default"   # "large", "larger"
compact = false
```

## Views and going back

Commands such as Clipboard History or Search Files open a view on the bar. Esc goes back one
step (it first closes the action panel and clears the search text), and ⌘Esc or Shift+Esc goes
back to root search. If you hide the bar in a view and come back within 90 seconds, it opens
where you left it; change the delay in `settings.toml` (`[bar] pop-to-root-after`).

## Ask AI

Tab on a plain query asks the on-device model; see [On-device AI](ai.md).
