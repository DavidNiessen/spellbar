# Window management

Move and resize the window you were using without touching the mouse. Every layout is a
command in root search: open the bar, type `left half` and press ↵. Give the ones you use most
a [hotkey](the-bar.md#favorites-aliases-and-hotkeys) and they work from anywhere.

## Layouts

| Group | Commands |
| --- | --- |
| Halves | Left Half, Right Half, Top Half, Bottom Half |
| Thirds | First Third, Center Third, Last Third, First Two Thirds, Center Two Thirds, Last Two Thirds |
| Quarters | Top Left, Top Right, Bottom Left and Bottom Right Quarter |
| Sixths | Top Left, Top Center, Top Right, Bottom Left, Bottom Center and Bottom Right Sixth |
| Size | Maximize, Almost Maximize, Maximize Height, Reasonable Size, Center, Toggle Full Screen |
| Displays | Next Display, Previous Display |
| Undo | Restore puts the window back where it was before Spellbar moved it |

Layouts use the display's free area, without the dock, task bar or panels, and follow a
portrait display: thirds stack vertically there. Settings › Window Management sets a gap
between windows and the screen edges (0 to 64 pixels; 8 unless you choose another, and 0
lets windows touch).

## Custom commands

Make your own window commands in Settings › Window Management › Custom Commands: a name such
as "Left 60%", the display (the current one, the primary one or a numbered one), and either a
built-in position or a region you draw on a picture of the display. Drag to draw; hold Shift
for 1 % steps instead of 5 %. A command can also have its own gap. Each one is in root search
and takes an alias and a hotkey in Settings › Commands like any other command.

## Window layouts

A layout arranges several windows at once. Each of its windows is an app, a file or folder, or
a link, with a display and a position or region. Running the layout opens what is not open
yet, waits for its window (up to 15 seconds), puts every window in its place and brings them
to the front, so that the first window of the layout ends up on top. A window whose title
contains the given text is used if one is open, which tells two windows of one app apart.

- **Save Window Layout** in the bar keeps the windows you have open as a new layout; type its
  name as the argument.
- **Use Current Windows** in the layout editor does the same for the layout you are editing.
- **Manage Window Layouts** opens the editor.

Run a layout from the bar by its name, or give it an alias or a hotkey. If some windows could
not be placed (an app that is not installed, a display that is not connected, a window that
never appeared) the HUD says which, and the rest are still arranged. A missing display falls
back to the primary one.

### The layouts file

Commands and layouts are kept in `window-layouts.toml` in the configuration folder. You can
edit it by hand; changes apply as soon as you save, and an entry with a mistake is left out
and listed under Problems in Settings, so the others keep working.

```toml
[[commands]]
name = "Left 60%"
x = "0%"
y = "0%"
width = "60%"
height = "100%"
# display = 2      # "current" (the default), "primary" or a display number
# gap = 8          # instead of the gap from Settings

[[layouts]]
name = "Coding"

[[layouts.slots]]
app = "code.desktop"      # an application: its ID or its name
display = "primary"
position = "left-half"    # a built-in position, or x, y, width and height

[[layouts.slots]]
url = "https://docs.rs"   # or file = "~/notes/today.md"
title = "Docs.rs"         # a window whose title contains this is used if it is open
position = "right-half"
```

Lengths are shares of the display's free area (`"60%"` or `0.6`) or pixels (`640` or
`"640px"`). Positions use the names of the built-in commands in lower case with dashes:
`left-half`, `first-two-thirds`, `top-right-quarter`, `bottom-center-sixth`, `maximize`,
`almost-maximize`, `center` and so on. Displays are numbered 1 for the primary display, then
from left to right and top to bottom. Spellbar adds an `id` to each entry; it is what aliases
and hotkeys refer to, so keep it when you rename an entry.

## Search menu items

**Search Menu Items** lists every menu item of the app you were using, with its path
(File › Export › PDF), its shortcut, a check mark for items that are on, and a Disabled tag for
items the app does not allow right now. ↵ returns to the app and chooses the item. ⌘⇧C (Ctrl
Shift C) copies the path, ⌘R (Ctrl R) reads the menus again. Menus are remembered for each app
for 10 minutes; reload them when an app has changed its menus since.

Turn on **Menu Items in Root Search** in Settings › Window Management to find the front app's
menu items as you type in the bar (from two characters on; only enabled items).

What can be read depends on the system:

- **macOS** reads the menu bar through the Accessibility permission. Search Menu Items asks
  for it when it is missing.
- **Windows** reads classic menu bars. Apps without one (most modern apps) are read through
  UI Automation: their menus, and the buttons of their tool bars and ribbon where the app
  exposes them. Some apps expose nothing; the view then says so.
- **Linux** reads global menus over D-Bus (`com.canonical.dbusmenu`), which Qt and KDE apps
  export when a global menu is in use and GTK 3 apps export with `appmenu-gtk-module`. Apps
  that keep their menus inside the window (most GTK 4 and Electron apps, GTK apps without
  the module) can't be read, and neither can apps on Wayland.

## Window switcher

**Switch Windows** lists every window on every desktop, with its app's icon, and marks
minimized windows and those on another desktop. ↵ switches to it; actions minimize or close it
or quit its app.

## Per system

- **macOS** needs the Accessibility permission. Windows on other Spaces show in the switcher
  only with the Screen Recording permission.
- **Windows** has no shared full-screen mode, so Toggle Full Screen is not listed there.
- **Linux on X11** works out of the box. **Wayland** does not let apps move other apps'
  windows, so these commands and layouts say they are not available there.
