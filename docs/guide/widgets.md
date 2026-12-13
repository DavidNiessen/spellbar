# Widgets

Widgets show live information without opening a command: the time in other cities, your next
meetings, running timers, recent clips, how busy the computer is, and what plugins add.

## Where they live

- **The widget row** in the bar, above the results while the search is empty. ↑ from the first
  result enters it; ← and → move, ↵ runs a widget's action, ↓ or Esc go back.
- **The desktop**: a widget in its own borderless window, kept below other windows or as a
  normal window. Positions snap to a grid and are remembered per display arrangement. Lock
  them and clicks pass through; **Unlock Desktop Widgets** makes them movable again.
- **The dock**: a slim strip of small widgets on any screen edge, optionally hidden until the
  pointer reaches the edge.

## Built-in widgets

Clock, World Clock, Calendar (up next), Timers, Recent Clipboard and System (CPU, memory and
network use). Plugins from the [store](store.md) add more, such as GitHub notifications, feed
headlines or system monitor charts.

## Customize

**Customize Widgets** (or the **Edit** tile at the end of the row) opens customize mode:

| Key | Action |
| --- | --- |
| ← / → | Select a widget |
| ⌥← / ⌥→ | Move it |
| S | Cycle its size: small, medium, large |
| ⌫ | Remove it |
| ↓ | Open the gallery of every widget to add one |
| D / K | Pin it to the desktop / add it to the dock |
| ↵ / Esc | Save / cancel |

The layout is kept in `widgets.toml`; edits by hand apply at once. On Wayland, desktop widgets
are normal windows, since the compositor decides where windows go.
