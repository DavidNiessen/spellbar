# Design language

Status: draft · Last updated: 2026-12-15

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

Animate only `transform` and `opacity`. With reduced motion (Spellbar's setting or the OS's)
every animation and transition becomes instant; see section 6.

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
⌘⇧F reveal in the file manager, ⌘E edit, ⌘D duplicate, Ctrl+X delete). The SDK's `Reveal`
preset gets ⌘⇧F unless the plugin gives it another shortcut or uses ⌘⇧F for another action.

## 6. Accessibility

Spellbar targets WCAG 2.2 AA in every window (SET-9). These are the rules; `src/a11y.test.tsx`
(axe-core over every window and settings page in jsdom) and `scripts/a11y-audit.mjs` (axe-core,
contrast, target sizes and a focus-ring check in Chromium against the development server)
check them.

**Semantics**

- The bar is the combobox pattern: focus stays in the search field, the result list is a
  `listbox`, the active row is exposed with `aria-activedescendant`. Sections are `group`s
  named by their headers, so the section of the selected option is read. Grids, the action
  panel, the widget row and app pickers follow the same pattern.
- Every control has an accessible name; icon-only buttons name what they act on ("Remove
  Timers from the dock"). Several fields in one settings row name themselves (`label` on
  `NumberField`). Names start with the visible label (WCAG 2.5.3); rows that hold a title and a
  description may add the description.
- Each window has one `main` landmark and a level-one heading (visually hidden where the
  window shows none, with the global `visually-hidden` class).
- Lists stay lists: an element with a role of its own (`alert`) goes inside the `li`.
- Key caps (`Kbd`) are one image named in words ("Control Shift C").

**Announcements**

- Changes that happen away from focus are announced through `announce()` from `@spellbar/ui`:
  one polite and one assertive `aria-live` region per window, created once and kept, because
  a live region inserted together with its text is not read everywhere. Failures are
  assertive, everything else polite.
- Quick sequences are settled first: the bar's result count is said 600 ms after typing and
  loading stop (`createAnnouncer`); streaming AI answers and translations are read by whole
  sentences at most every 1.5 s and the rest when they end (`createStreamAnnouncer`). A
  transcript is never a live region of its own.
- Status text that is always on screen (the bar's footer toasts, a settings page's notice) may
  be its own `role="status"` element, as long as the element exists before its text changes.
- The HUD and alert windows never take focus, so screen readers that only read the focused
  window may miss them. Native announcements (NSAccessibility announcements, UI Automation
  notifications, AT-SPI) would close this gap; they are not built yet.

**Keyboard and focus**

- The full product, settings included, is usable without a mouse. Anything dragged has a
  keyboard way: Alt+arrows on reorderable rows, a slider for widget sizes, fields beside the
  region picker, arrow keys in the widget customizer.
- Every focusable control shows a focus ring of at least 2 px in `--g-accent` (an outline, so
  forced colors keep it; `tokens.css` adds a `Highlight` outline there for any control whose
  ring is a shadow). Controls that appear on hover also appear on `:focus-within`.
- Dialogs trap Tab and Shift+Tab (skipping disabled buttons), close on Escape and give focus
  back to where it was. Menus are not tab stops: arrows, Home and End move, Escape and Tab
  close them.
- Composite widgets use roving focus (segmented controls, the settings sidebar) or
  `aria-activedescendant`; a `toolbar` role is only used where arrow keys move along it.

**Contrast, color and size**

- Text colors meet 4.5:1 on the panel, raised surfaces and the selection in the built-in
  themes, tertiary text and placeholders included; text in the accent color uses
  `--g-accent-strong`; semantic colors used as text (success, warning, danger) meet 4.5:1 too.
  The theme checks warn below that, High Contrast meets 7:1, and roles a theme leaves out are
  derived so they keep 4.5:1.
- Opacity is not used to dim text that is still meant to be read; dimmed rows dim their icon
  and soften the text to the secondary color.
- Color is never the only signal: errors carry an icon and text, states have text or a
  switch.
- Pointer targets are at least 24 × 24 px (WCAG 2.5.8), or spaced so a 24 px circle around
  each does not touch the next.
- At 200 % text zoom (or a narrow window) settings rows stack their control under the label,
  controls wrap, and data tables scroll sideways instead of overlapping.

**Motion and contrast preferences**

- `prefers-reduced-motion` and Spellbar's Reduce Motion (`data-reduce-motion`) make every
  animation and transition instant (1 ms, so `animationend` still fires), including ones with
  their own durations; script-driven motion checks `motionReduced()` (smooth scrolling, the
  compact-mode spring).
- High-contrast themes ship with the app and follow the OS: the default theme becomes High
  Contrast while the system asks for more contrast, and with forced colors the system's
  colors win over any theme. Every window, chat and translator included, follows the theme
  and these preferences live.

## 7. Icons

One outline icon set (24 px grid, 1.5 px stroke) shared by the app, the SDK and the website,
with tinted square tiles for commands and real icons for apps, files and websites.

## 8. Copy

- **Paths** show as `~/…` when they are in the home folder, everywhere in the UI (settings,
  onboarding, the bar's forms), through one helper (`apps/desktop/src/paths.ts`, home folder
  injected by the main process); the full path stays in the tooltip, and copy actions and
  anything sent back to the main process use the full path.
- **Capitalisation.** Title case (major words capitalised; short articles, conjunctions and
  prepositions lower case unless first) for anything that names a thing or an act: setting
  labels, buttons and menu items, commands, page and section titles, dialog titles that are
  not questions, tags, and the names of kinds such as workflow trigger and step types
  ("Keyword in the Bar", "Run Command"), which also serve as card titles. Sentence case for
  anything that reads as a phrase or a sentence: select, segmented and radio options ("Only
  remind", "Last 7 days", "Default application"), questions ("Reset ranking?"),
  descriptions, hints, prose placeholders, notices, errors and empty states. Proper names
  (Caps Lock, Do Not Disturb, Spellbar) keep their capitals everywhere. The bar's dropdown
  options follow the same rule; accessible names that are never shown (the `aria-label` of a
  select) read like the visible label they stand for.
- **Terms.** A workflow's keyword trigger is "Keyword in the Bar" wherever it is named;
  placeholders show a real example ("translate"), not an abbreviation.
