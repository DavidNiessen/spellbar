# Keyboard shortcuts

⌘ is Cmd on macOS and Ctrl on Windows and Linux. The bar's own hotkey is ⌥Space unless you
chose another in Settings › General.

On Wayland, apps cannot listen for keys pressed in other apps, so Spellbar asks the desktop
to bind its hotkeys through the global shortcuts portal (KDE Plasma, GNOME 48 and later,
Hyprland and others). The desktop may ask you to confirm them and can change them in its own
keyboard settings, which **Desktop Shortcut Settings…** in Settings › General opens where the
desktop supports it. Item hotkeys go the same way. Desktops without the portal, such as Sway,
cannot give apps global hotkeys: Settings says so, and a shortcut you add in the desktop that
runs `spellbar toggle` (or `spellbar run <command>`) does the same job.

## In the bar

| Key | Action |
| --- | --- |
| ↵ | Run the selected item's first action |
| ⌘↵ | Its second action |
| ⌘K | Open the action panel |
| Esc | Close the action panel, clear the search, go back a view, then hide the bar |
| ⌘Esc or Shift+Esc | Back to root search |
| ↑ / ↓, Ctrl+N / Ctrl+P | Move the selection |
| ⌘↑ / ⌘↓ | Previous / next section |
| Page Up / Page Down | Page through the list |
| Tab | Next argument field; on a plain query, ask AI; with nothing typed, go through the scopes |
| ⌘1 … ⌘9 | Run the first nine favorites or results |
| ⌘, | Settings |
| ⌘Y | Preview the selected file |
| ⌘C | Copy the selected result's main value |
| ⌘⇧. | Copy the selected command's deep link |
| ↑ from the first result | Enter the widget row |
| ↑ / ↓ on an empty search | Older / newer searches from the [search history](the-bar.md#search-history) |
| ↓ in compact mode | Expand the bar without typing |

## Actions

These shortcuts mean the same in every command and plugin.

| Key | Action |
| --- | --- |
| ⌘O | Open |
| ⌘⇧F | Reveal in the file manager |
| ⌘E | Edit |
| ⌘D | Duplicate |
| Ctrl+X | Delete |
| ⌘⇧A | Add to or remove from favorites |
| ⌘⌥↑ / ⌘⌥↓ | Move a favorite up or down |

## In forms

| Key | Action |
| --- | --- |
| Tab / Shift+Tab | Next / previous field |
| ↵ | Submit, in a single-line field |
| ⌘↵ | Submit, in any field |

## In the widget row and customize mode

| Key | Action |
| --- | --- |
| ← / → or Tab | Move between widgets |
| ↵ / ⌘↵ | A widget's first / second action |
| ↓ or Esc | Back to the results |
| ⌥← / ⌥→ | Move the selected widget (customize mode) |
| S | Cycle its size (customize mode) |
| ⌫ | Remove it (customize mode) |
| D / K | Pin it to the desktop / the dock (customize mode) |

## Hyper key

The hyper key turns one key into Control, Option (Alt), Shift and Command (Super) held
together, a combination no application uses, so every hotkey you give it is free: hyper+T for
Terminal, hyper+B for your browser, and so on. Pressed and released alone, quickly, it does
something else: Esc by default.

Turn it on in Settings › General › Hyper Key › **Use a Hyper Key**, then choose the
**Trigger Key** (Caps Lock, Right Control, Right Option/Alt or Right Command/Super) and what a
**Quick Press** does (Esc or nothing); both can be chosen once the hyper key is on. In
`settings.toml`:

```toml
[hyper-key]
enabled = true
key = "caps-lock"      # "right-control", "right-alt", "right-meta"
quick-press = "escape" # "none"
```

A press counts as quick when nothing else was pressed meanwhile and the key was released within
0.4 seconds. While the hyper key is on, the key no longer does its usual job (Caps Lock no
longer locks capitals); turning it off or quitting Spellbar gives it back, and so does stopping
it from a terminal or a service manager (`SIGTERM`, `SIGINT` or `SIGHUP` on macOS and Linux).
Should Spellbar end without a chance to give it back (a crash, `kill -9`), the next start does:
while the key is taken over, what it was is saved in `hyper-key.json` in the data folder.

| Platform | How | Needs |
| --- | --- | --- |
| macOS | The key is mapped to F18 with `hidutil` while Spellbar runs, and an event tap turns F18 into the four modifiers | Input Monitoring and Accessibility; Settings shows a button to grant them |
| Windows | A low-level keyboard hook | nothing |
| Linux (X11) | The key's own meaning is cleared from the keymap and its presses are watched with the XRecord extension; the modifiers are sent with XTEST | the XRecord and XTEST extensions, which X.Org has |
| Linux (Wayland) | Not available: Wayland gives applications no way to watch or remap keys. Use a system-level remapper and map the key to the four modifiers there | |

## In the AI chat window

| Key | Action |
| --- | --- |
| ↵ | Send |
| ⌘N | New chat |
| ⌘F | Search chats |
| ⌘↑ / ⌘↓ | Previous / next chat |
| ⌘E | Rename |
| ⌘⌫ | Delete |
| ⌘I | Instructions for this chat |
| ⌘⇧V | Attach the clipboard |

## In a note window

| Key | Action |
| --- | --- |
| ⌘↵ | Tick the tasks on the selected lines, or make them tasks |
| ⌘N / ⌘⇧N | New note / the note in a new window |
| ⌘⇧D | Today's daily note |
| ⌘P | Find or create a note |
| ⌘⇧P | Pin the note on top |
| ⌘\ | Show or hide the list of notes |
| ⌘E | Edit or preview |

More in [notes](notes-and-focus.md#the-note-window).
