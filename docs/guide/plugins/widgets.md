# Widgets

A widget shows live information without opening a command: the time somewhere else, today's
meetings, a build's status, a chart. Spellbar shows widgets in three places:

| Surface | Where | How to add one |
| --- | --- | --- |
| **Widget row** | In the bar, above the results while nothing is typed | **Customize Widgets**, or ↑ from the first result, → to the **Edit** tile and ↵ |
| **Desktop** | A borderless window on the desktop, below other windows or as a normal window | **Pin to Desktop** in customize mode |
| **Dock** | A slim strip of small widgets on a screen edge, hidden until the pointer reaches the edge when auto-hide is on | **Add to Dock** in customize mode |

Spellbar has widgets of its own (Clock, World Clock, Up Next, Timers, Recent Clips, System),
and plugins add theirs. The contract is in [the extensions spec](../../spec/extensions.md), §5.

There are two kinds:

- **Template widgets** are React components, like commands, that render Spellbar's widget
  templates: a stat, tiles, a gauge, a chart, a list, a clock, timers, an image, text or an
  empty state. Spellbar draws them in its own style, in light and dark, accessibly. Use these
  whenever a template fits.
- **Canvas widgets** are an HTML page with your own CSS and JavaScript, shown in a sandboxed
  frame. They exist for visuals the templates cannot express (custom charts, art, games) and
  are reviewed more strictly.

`node packages/cli/bin/spellbar-plugin.js create --template widget` (or `canvas-widget`)
scaffolds either kind; [`examples/plugins/widgets`](../../../examples/plugins/widgets) has one
of each.

## The manifest

Widgets are listed under `widgets`, next to (or instead of) `commands`:

```json
{
  "widgets": [
    {
      "name": "focus",
      "title": "Focus",
      "description": "Minutes of focus today against a daily goal.",
      "sizes": ["small", "medium", "large"],
      "interval": "1h",
      "preferences": [
        { "name": "goal", "type": "text", "title": "Daily Goal (minutes)", "default": "120" }
      ]
    },
    {
      "name": "orbit",
      "title": "Orbit",
      "kind": "canvas",
      "entry": "assets/orbit/index.html",
      "sizes": ["medium", "large"]
    }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `name` | Unique within the plugin. A template widget's module is `dist/widgets/<name>.js`, built from `src/widgets/<name>.tsx`. |
| `title`, `description` | Shown in the widget gallery. |
| `kind` | `template` (the default) or `canvas`. |
| `entry` | Canvas widgets only: the HTML page, inside the plugin folder. |
| `sizes` | Any of `small` (3 of the row's 12 columns), `medium` (6) and `large` (12). The user picks one; the first is the default. |
| `interval` | How often the widget renders again on its own, at least `1m`. Without one it renders when placed, resized or when it changes its own state. |
| `preferences` | Like a command's: set in Settings › Extensions, read with `getPreferenceValues()`. |

## Template widgets

A template widget's module exports a component. It gets the placement's `size` and its own
`widget` name, and returns a `Widget` with one template inside:

```tsx
import { Action, ActionPanel, Widget, type WidgetProps } from "@spellbar/api";
import { useState } from "react";

export default function Counter({ size }: WidgetProps) {
  const [count, setCount] = useState(0);
  return (
    <Widget
      title="Counter"
      actions={
        <ActionPanel>
          <Action title="Add One" onAction={() => setCount(count + 1)} />
        </ActionPanel>
      }
    >
      {size === "small" ? (
        <Widget.Stat value={count} label="clicks" />
      ) : (
        <Widget.Chart kind="sparkline" points={[1, 4, 2, count]} value={count} label="clicks" />
      )}
    </Widget>
  );
}
```

| Template | Shows |
| --- | --- |
| `Widget.Stat` | One value with a label, unit, icon and a trend (`{ direction: "up", text: "+4%" }`). |
| `Widget.Tiles` with `Widget.Tile` | A few values side by side. |
| `Widget.Gauge` | A value between `min` and `max` as a `ring` or a `bar`. |
| `Widget.Chart` | Points as a `sparkline`, `line` or `bar` chart, with a headline value. |
| `Widget.List` with `Widget.List.Item` | Rows with a title, subtitle, icon, accessory and their own actions. |
| `Widget.Clock` | The time in one or more time zones (IANA names), ticking in the app. |
| `Widget.Timers` with `Widget.Timer` | Countdowns (`endsAt`) and stopwatches (`startedAt`), ticking in the app. |
| `Widget.Image`, `Widget.Text`, `Widget.Empty` | An image, a short Markdown text, a message. |

Every template takes a `tone` (`neutral`, `accent`, `success`, `warning`, `danger`). The
widget's first action runs when the user clicks it or presses ↵ on it in the row; ⌘↵ (Ctrl+↵)
runs the second.

**Running.** A placed widget runs in the plugin host like a command and stays mounted: state,
timers and `useEffect` work as usual, and every render reaches its surfaces. Like background
commands, widgets never ask for capabilities: an undecided capability is refused, so let the
user allow it from one of your commands or from Settings › Extensions. The scheduler renders a
widget again on its `interval` (never more often than every minute, every 10 seconds while the
bar shows it), and only while a surface shows it.

**Testing.** `renderWidget` from `@spellbar/api/testing` renders a widget at a size against a
mock host:

```tsx
const { view } = await renderWidget(Counter, { size: "small" });
await view.action("Add One");
expect(view.find("widget-stat")?.props.value).toBe("1");
```

## Canvas widgets

A canvas widget is a page: `entry` and whatever it loads from its folder (scripts, styles,
images, fonts). Spellbar serves the folder to a frame that

- runs with `sandbox="allow-scripts"`: an opaque origin, no access to Spellbar's pages,
  storage or cookies, no forms, popups or navigation of the app;
- gets a strict content security policy: scripts, styles, images and fonts only from the
  widget's own folder (no inline scripts), **no network** (`connect-src 'none'`), no nested
  frames, workers or plugins;
- reaches the app only through `window.spellbar`, a bridge Spellbar loads before your scripts.

```js
const count = await window.spellbar.storage.get("count");
await window.spellbar.storage.set("count", (count ?? 0) + 1);
const prefs = await window.spellbar.preferences();
const response = await window.spellbar.fetch("https://api.example.com/stars"); // needs `network`
await window.spellbar.open("https://example.com"); // web and mail links only
window.spellbar.onResize((size) => draw(size));
window.spellbar.onThemeChange((theme) => draw(theme.tokens.accent));
```

| Bridge | Does |
| --- | --- |
| `storage.get/set/remove/all` | The plugin's local storage, shared with its commands. |
| `preferences()`, `environment()` | The widget's preferences; the app's version, platform and appearance. |
| `fetch(url, init)` | A web request through the app, allowed only for hosts in the plugin's `network` capability and logged in the privacy audit. Answers `{ status, ok, headers, text(), json() }`. |
| `open(url)` | Opens an `http`, `https` or `mailto` link in the browser. |
| `system.stats()` | CPU, memory and network use (as `getSystemStats()` answers it), allowed by the plugin's `system.stats` capability. |
| `size`, `onResize()`, `visible` | The placement's size, and whether the widget is on screen. |
| `theme`, `onThemeChange()` | The app's look: `appearance` (`light` or `dark`), the theme's `id` and its design `tokens` (`panel`, `text`, `text-secondary`, `accent`, `accent-contrast`, `separator`, `radius-md`, `font-sans`, …). |

**Matching the app's theme.** The page's root element carries the theme as custom properties,
`--spellbar-<token>`, and `data-theme="light|dark"`, updated as the user switches themes, so a
stylesheet follows the app without script:

```css
body {
  color: var(--spellbar-text, #1d1d1f);
  font-family: var(--spellbar-font-sans, system-ui);
}
.bar {
  background: var(--spellbar-accent, #6e56cf);
  border-radius: var(--spellbar-radius-md, 8px);
}
```

**Budget.** A canvas widget must stay cheap. The bridge caps animation frames at 30 a second
and stops them while the widget is hidden (the bar closed, scrolled out of the row, a covered
desktop), and runs timers no more often than every 100 ms (every second while hidden). The
window that shows the frame pings it every 2 seconds and unloads it, with a **Restart** button,
when it has not answered for 10 seconds or (where the webview reports it) its script heap
passes 64 MB. These guards are for well-meaning pages; the sandbox and the policy are what keep
a page from doing harm.

Template widgets cost nothing between renders. Prefer them.

## The user's side

- **Customize mode** (the **Edit** tile, or **Customize Widgets**): ← → choose a widget, ⌥← ⌥→
  move it, **S** changes its size, ⌫ removes it, ↓ goes to the gallery where ↵ adds the chosen
  widget; ↵ in the row saves, Esc cancels.
- **The row** holds up to 12 widgets; four small ones fill it, more scroll sideways.
- **Desktop widgets** snap to a 16 px grid while dragged or resized and remember their place per
  arrangement of displays: the same widget can sit in different places with and without an
  external display. Locked widgets ignore the pointer (clicks reach the desktop below).
- Everything is kept in `widgets.toml` in Spellbar's config folder, which can be edited by hand;
  Spellbar applies changes as the file is saved.

## Per platform

| | Below other windows | Click-through when locked |
| --- | --- | --- |
| macOS | The desktop window level, on every Space | Yes |
| Windows | Bottom of the window order, kept there | Yes |
| Linux (X11) | `_NET_WM_STATE_BELOW`, skipped by the taskbar and pager | Yes |
| Linux (Wayland) | Not available: compositors do not let apps place windows or keep them below others, so desktop widgets are normal windows the compositor places | Depends on the compositor |
