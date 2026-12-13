# Design language

Status: draft · Last updated: 2026-12-11

## 1. Character

Quiet, quick, precise. The bar should feel like part of the operating system on every platform:
translucent, soft-cornered, sharp type, and motion that confirms rather than decorates.

## 2. Bar layout

```
┌──────────────────────────────────────────────────────────────┐
│ ‹  Search for apps and commands…        [arg] [arg]   [▾ ]   │  search bar  56 px
├──────────────────────────────────────────────────────────────┤
│ ▢ ▢ ▢ ▢   widget row (empty query only)                      │
│ SUGGESTIONS                                                  │  section header 28 px
│ ■  Terminal                  Utilities          Application  │  row 44 px
│ ■  Toggle Dark Mode                                 Command  │
│ ...                                                          │
├──────────────────────────────────────────────────────────────┤
│ ■ Spellbar · toast area        Open ↵  │  Actions ⌘K         │  footer  40 px
└──────────────────────────────────────────────────────────────┘
```

| Property | Value |
| --- | --- |
| Width | 760 px (Default), 840 px (Large), 920 px (Larger); the larger sizes zoom the whole bar, type and icons included, by the same factor (BAR-11) |
| Height | 480 px at Default (scaled with the size), fixed so the window never resizes under the pointer; compact mode shows only the search bar (56 px) until there is a query (or ↓), then grows to the full height at once rather than to fit the results, so it does not resize again with every keystroke, and collapses when the query is cleared |
| Position | horizontally centred, top edge at 22 % of the screen height |
| Corner radius | 14 px panel, 8 px rows and controls |
| List / detail split | 40 % / 60 % when a detail pane is shown |
| Row content | 24 px icon, title (14 px, medium), subtitle (14 px, secondary), right-aligned accessories |
| Form | Two columns: right-aligned labels (13 px, medium, secondary) in the left 28 %, controls 32 px high (text areas from 112 px) on the right; hints (12 px, tertiary) and errors (12 px, danger, with an alert icon) under the control; required fields carry a faint asterisk |

## 3. Tokens

Tokens live in `@spellbar/ui` and are shared by the app, the website and themes.

- **Color roles**: `bg.panel`, `bg.row.hover`, `bg.row.selected`, `text.primary`,
  `text.secondary`, `text.tertiary`, `border.subtle`, `accent`, `accent.contrast`,
  `success`, `warning`, `danger`, plus eight tag colors. Light and dark sets; themes override
  roles, never individual components.
- **Type**: the system UI font (SF Pro on macOS, Segoe UI Variable on Windows, the desktop
  font or Inter on Linux) and a monospace for code; sizes 12 / 13 / 14 / 16 / 20 / 28.
- **Spacing**: 4 px grid (4, 8, 12, 16, 20, 24, 32).
- **Elevation**: translucent material + 1 px inner border + one soft shadow.

All text and icon color pairs meet WCAG 2.2 AA contrast in both built-in themes; the theme
editor warns when a custom theme does not, and refuses one whose text cannot be read.

**Themes** (EXT-10, [extensions.md](extensions.md) section 7.8) set the color roles per
appearance, the two corner radii, the font family and base size (the type scale follows it:
base −2, −1, 0, +2, +6, +14), how translucent the panel is, and the density (row and field
heights). The values in `tokens.css` are the default theme's; `@spellbar/ui`'s `theme` module
turns any theme into the same custom properties. Built in: Spellbar (the default), High
Contrast (AAA, solid panels, bolder borders and selection), Paper, Grove, Ember and Midnight.
Theme switches fade the colors over in 180 ms, instantly with reduced motion. (View
transitions are not used: WebKitGTK crashes in them in transparent windows.)

## 4. Motion

Animate only `transform` and `opacity`. Every duration halves (or becomes 0) with the OS
reduce-motion setting.

| Moment | Animation |
| --- | --- |
| Bar appears | 120 ms, opacity 0 → 1, scale 0.98 → 1, ease-out `cubic-bezier(0.2, 0.8, 0.2, 1)` |
| Bar hides | 90 ms, opacity 1 → 0, scale 1 → 0.99, ease-in |
| Height change (compact mode only) | spring, stiffness 520, damping 42, animated on the native window where it has a material of its own (macOS, Windows); on Linux the window takes its new size at once and the panel reveals or hides its lower part with a 240 ms clip (collapse: clip first, then shrink). Content never reflows mid-animation; instant with reduced motion |
| Selection move | highlight slides between rows in 80 ms; instant when holding an arrow key |
| Push view | new view slides in 12 px from the right with fade, 140 ms; pop reverses |
| Action panel | 110 ms scale 0.96 → 1 from the bottom-right anchor |
| Toast | slides up 6 px with fade, 150 ms; auto-dismiss after 2 s for success |
| HUD | fade and scale 0.95 → 1, 140 ms, auto-hide after 1.5 s |
| Loading | 2 px indeterminate bar under the search field after 150 ms (never for fast operations) |

Performance rules: no layout animations on lists longer than the viewport, virtualised lists
above 100 items, and no animation may delay input handling.

## 5. Keyboard

⌘ is Cmd on macOS and Ctrl on Windows and Linux.

| Key | Action |
| --- | --- |
| ↵ | Primary action |
| ⌘↵ | Secondary action |
| ⌘K | Action panel |
| Esc | Close the panel, clear the query, pop the view, then hide the bar |
| ⌘Esc or Shift+Esc | Pop to root |
| ↑ / ↓, Ctrl+N / Ctrl+P, Ctrl+J / Ctrl+K (optional) | Move selection |
| ↑ on an empty query (from the first row; after the widget row when one is shown) | Previous searches, newest first; ↓ goes back toward the newest and past it to the empty query; editing ends it; the footer shows "Search History · n of m" (BAR-12) |
| ↓ in compact mode, collapsed | Expand without typing |
| ⌘↑ / ⌘↓ | Previous / next section |
| Page Up / Page Down | Page through the list |
| Tab | Next argument field; on a plain query, ask AI; in a form, next field (Shift+Tab: previous) |
| ⌘↵ in a form | Submit the form (↵ too in single-line fields; in a text area ↵ starts a new line) |
| ⌘1 … ⌘9 | Run the nth result / favorite |
| ⌘, | Settings for the selected command |
| ⌘F | Add to or remove from favorites |
| ⌘Y | Preview (quick look) |
| ⌘C on a result | Copy its primary value |

Item action shortcuts are consistent across built-ins and plugins (for example ⌘O open,
⌘⇧O reveal, ⌘E edit, ⌘D duplicate, Ctrl+X delete). The SDK's preset actions use them
automatically.

## 6. Accessibility

- Every result row is an option in a listbox with name, description and position; selection
  changes are announced. Toasts are live regions.
- Focus never leaves the search field while browsing results; the active row is exposed via
  `aria-activedescendant`.
- High-contrast themes ship with the app and follow the OS high-contrast setting: the default
  theme becomes High Contrast while the system asks for more contrast, and with forced colors
  the system's colors win over any theme.
- The full product, including settings, is usable without a mouse.

## 7. Icons

One outline icon set (24 px grid, 1.5 px stroke) shared by the app, the SDK and the website,
with tinted square tiles for commands and real icons for apps, files and websites.
