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
between windows and the screen edges (0 to 64 pixels).

## Window switcher

**Switch Windows** lists every window on every desktop, with its app's icon, and marks
minimized windows and those on another desktop. ↵ switches to it; actions minimize or close it
or quit its app.

## Per system

- **macOS** needs the Accessibility permission. Windows on other Spaces show in the switcher
  only with the Screen Recording permission.
- **Windows** has no shared full-screen mode, so Toggle Full Screen is not listed there.
- **Linux on X11** works out of the box. **Wayland** does not let apps move other apps'
  windows, so these commands say they are not available there.
