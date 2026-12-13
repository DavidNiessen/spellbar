# Accessibility

Spellbar is built to be used with a keyboard alone, with a screen reader, with high contrast
and without motion. This page lists what you get and where it stops.

## Keyboard

Everything works without a mouse. In the bar, focus stays in the search field while ↑ and ↓
move through the results; see [Keyboard shortcuts](keyboard.md) for every key.

In Settings:

- **Tab** moves between controls; every focused control shows a ring in the accent color.
- The sidebar moves with ↑, ↓, Home and End; type in **Search settings** and press ↓ to go
  through the matches.
- Choices drawn as segmented buttons move with the arrow keys.
- Hotkey recorders take the next key combination; Backspace or Delete clears it, and Tab
  leaves the recorder as usual.
- Lists you would drag to reorder also move from the keyboard: on a fallback command,
  **Alt+↑** and **Alt+↓** move it, **Space** turns it on or off and **Delete** removes one you
  added. Workflow steps have move-up and move-down buttons.
- The window region picker has **Left**, **Top**, **Width** and **Height** fields next to the
  picture of the display, so a region can be typed instead of drawn.
- Dialogs keep focus inside until you answer them, Escape cancels them, and focus goes back to
  where it was.

Desktop widgets show their controls while the keyboard is in them; their size handle is a
slider that the arrow keys, Home and End move through the widget's sizes. In the widget row,
**Customize Widgets** works with arrows, ⌥ arrows, S, ⌫, D, K and ↵ (its hint line lists
them).

## Screen readers

- Results are options in a list, grouped by section, with the selected one announced as you
  move. When typing pauses, Spellbar says how many results it found.
- Messages in the bar's footer (Copied, a failure), the HUD and timer alerts are announced;
  failures interrupt, confirmations wait their turn.
- AI chat answers and translations are read sentence by sentence as they arrive, not word by
  word, and the rest when they finish.
- Every control has a name; icon buttons say what they do ("Remove Timers from the dock").
- Shortcuts are read as words, such as "Control Shift C".

The HUD and timer alerts are separate windows that never take focus. Most screen readers
read live announcements only from the window in focus, so these may go unheard while you
work in another app; the bar's own messages are always read.

## Contrast and color

- The built-in themes meet WCAG 2.2 AA: 4.5:1 for every text color, including the faint ones
  for section headers, hints and placeholders, on the panel and on the selection.
- **High Contrast** meets AAA (7:1) with solid panels and bolder borders. While your system
  asks for more contrast, the default theme switches to it by itself.
- With the system's forced colors on (Windows high contrast), the system's colors win over
  any theme and focus rings are drawn in its highlight color.
- The theme editor checks every pair of colors as you edit and warns below AA.
- Color is never the only sign: errors have an icon and text, switches say On or Off to screen
  readers, and turned-off items keep a switch that says so.

## Motion

**Reduce Motion** in Settings › Appearance (`reduce-motion = true` under `[appearance]`)
turns off every animation: the bar appearing, views sliding, the selection highlight, theme
fades, compact mode, spinners. Spellbar also follows the system's own reduce-motion setting.

## Text size

**Interface Size** in Settings › Appearance makes the bar larger (Large and Larger zoom type
and icons together). The settings, chat, notes and translator windows follow the system's
display scaling and keep working at 200 %: rows stack their controls under their labels, and
the commands table scrolls sideways rather than squeezing its columns.

## Reporting problems

If something cannot be reached from the keyboard, is not read, or is hard to see, please
[open an issue](https://github.com/DavidNiessen/spellbar/issues) with the window and what you
used (screen reader, system setting). Developers can run the checks Spellbar's own tests use:
`pnpm --filter @spellbar/desktop test` runs axe-core over every window, and
`node scripts/a11y-audit.mjs` runs it in a browser against the development server, contrast
and focus rings included.
