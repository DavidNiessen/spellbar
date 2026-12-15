# Notes and focus sessions

## Notes

Notes are plain Markdown files in a folder you choose, so any editor, sync tool or git can
use them too. Spellbar keeps them in `notes/` of its data folder until you pick another
folder in Settings › Notes.

| Command | What it does |
| --- | --- |
| **New Note** | Opens a note window with a new note; give it a title as an argument or start typing |
| **Open Daily Note** | Today's note in `Daily/`, created with today's date as its title and an empty task |
| **Search Notes** | Searches titles and text in the bar, with a preview; ↵ opens the note, and **Create Note** makes one titled with what you typed when no note has that title |
| **Open Notes** | Opens the note window where you left it |

Root search finds notes by title (turn that off with **Notes in Root Search**). Type `n` and
Space to search inside your notes instead.

### The note window

The editor formats Markdown as you type: headings grow, `**bold**`, `*italic*` and `` `code` ``
look the part while their marks stay visible, and task boxes (`- [ ]`) take the place of the
bullet and can be ticked with a click. Notes save as you type; the title is the first line,
and a new note's file is named after it on its first save. A new note you leave empty is
deleted when you close its window or open another note, so it does not linger in the list.

| Keys | Action |
| --- | --- |
| ↵ | In a list, start the next item; in an empty last item, end the list |
| ⌘↵ | Tick or untick the tasks on the selected lines, or turn the lines into tasks |
| ⌘B, ⌘I, ⌘⇧X, ⌘⇧C, ⌘K | Bold, italic, strikethrough, code, link |
| ⌘N | New note |
| ⌘⇧N | Open the note in a new window |
| ⌘⇧D | Today's daily note |
| ⌘P | Find a note (↵ opens it, or creates one with that title) |
| ⌘⇧P | Pin the note: its window stays above other windows |
| ⌘\ | Show or hide the list of notes |
| ⌘E | Switch between editing and the preview |
| ⌘F | Find and replace in the note |
| ⌘S | Save now |

The **More** menu copies the note as Markdown, HTML (for mail and documents) or plain text,
exports it as a Markdown or HTML file, shows it in its folder, or moves it to the Trash.

If another program changes the open note and you have no unsaved typing, the window shows
the new text. If you were typing, it asks whether to use the version on disk or keep yours.
A note deleted or moved outside Spellbar can be saved again from the window.

## Focus sessions

A focus session is a goal and a length of time, with distracting apps and sites kept out of
the way. Start one from the bar:

- type `focus 45m write the report`, `focus 1h30 slides` or `focus on the budget`; the bar
  answers with the length, the goal, when it ends and the preset, and ↵ starts it;
- or run **Start Focus Session** with a goal, an optional length (25 minutes unless you set
  another default) and a preset.

**Pause Focus Session** (then **Resume**), **Extend Focus Session** (5 minutes unless you give a length) and
**End Focus Session** are in root search while a session runs. **Focus History** lists past
sessions with today's, this week's and all-time totals; ↵ starts a session again.

### The focus bar

A small bar floats at the top of the screen with your goal, the time left and buttons to
pause, add five minutes and end the session (ending asks first). Drag it anywhere. When a
blocked app or site comes to the front, a note opens under it with **Allow** for the rest of
the session, **Quit** (for an app whose window is still open) and **Back to Work**. Turn the bar off in Settings › Focus and the
reminders appear as a short message instead. When a session runs its full length, Spellbar
sends a notification.

### Presets

A preset either blocks what it lists or allows only what it lists. Each lists built-in
categories (social media, video and streaming, news, games, shopping, chat), apps and sites.
Spellbar comes with **Deep Work** and **Deep Work, No Chat**; add your own in Settings ›
Focus or edit `focus-presets.json` in the configuration folder.

What happens to a blocked app is up to you: Spellbar minimizes its window and offers to quit
it (the default), asks it to quit, or only reminds you. The system's own apps are never
blocked.

### What focus sessions can't do

- **Sites are not blocked on the network.** Spellbar sees which site a browser shows from the
  window title, the same way [context awareness](the-bar.md) does. A blocked site gets a
  reminder in the focus bar; the page itself stays open. A site that hides its name in the
  title can go unnoticed.
- **Do Not Disturb** turns on during a session only on GNOME, where Spellbar holds back
  notification banners and puts the setting back afterwards. macOS and Windows offer apps no
  way to change Focus or Focus Assist, so turn those on yourself; Settings › Focus says when
  your system can't.
- Minimizing needs a window manager that lets apps minimize windows. On Wayland, Spellbar
  sees the front app only where the desktop tells it, so blocking may not work there.
