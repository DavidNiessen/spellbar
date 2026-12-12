// The tips, and which one comes next. Each tip is about something Spellbar does today.

export interface Tip {
  /** Stable, so read marks survive new tips being added. */
  id: string;
  /** The tip; `[mod+K]` names a shortcut, written for the platform by {@link tipText}. */
  text: string;
}

export type Platform = "macos" | "windows" | "linux";

const MAC_KEYS: Record<string, string> = { mod: "⌘", shift: "⇧", alt: "⌥", enter: "↩" };

/** A shortcut such as `mod+Shift+V` as the platform writes it: ⌘⇧V, or Ctrl+Shift+V. */
export function shortcut(keys: string, platform: Platform): string {
  const parts = keys.split("+");
  if (platform === "macos") {
    return parts.map((key) => MAC_KEYS[key.toLowerCase()] ?? key).join("");
  }
  return parts.map((key) => (key === "mod" ? "Ctrl" : key)).join("+");
}

/** The text of `tip` with its shortcuts written for `platform`. */
export function tipText(tip: Tip, platform: Platform): string {
  return tip.text.replace(/\[([^\]]+)\]/g, (_, keys: string) => shortcut(keys, platform));
}

export const TIPS: Tip[] = [
  {
    id: "action-panel",
    text: "[mod+K] opens every action of the selected item, with their shortcuts.",
  },
  {
    id: "second-action",
    text: "[mod+Enter] runs an item's second action: calculator answers paste instead of copy.",
  },
  {
    id: "pop-to-root",
    text: "[Esc] goes back one view; [Shift+Esc] goes all the way back to root search.",
  },
  {
    id: "calculator",
    text: "Type sums, units or dates straight into the bar: “5 km in mi”, “3 days from now”.",
  },
  { id: "time-zones", text: "Type “time in Tokyo” to see the time in another city." },
  { id: "clipboard", text: "Clipboard History keeps what you copied; pin clips you need often." },
  {
    id: "paste-sequentially",
    text: "In Clipboard History, [mod+Shift+V] pastes clips one after another.",
  },
  {
    id: "snippets",
    text: "Snippets expand as you type in any app; placeholders like {date} and {clipboard} fill themselves.",
  },
  {
    id: "quicklinks",
    text: "Quicklinks open a URL with what you type: make one for any site's search page.",
  },
  {
    id: "aliases",
    text: "Give any command an alias or a global hotkey: select it, open the action panel and pick one.",
  },
  {
    id: "favorites",
    text: "Favorites stay at the top of the empty bar: add one from any item's action panel.",
  },
  {
    id: "scopes",
    text: "Press Tab on an empty query to search only apps, files, clipboard, emoji or settings.",
  },
  {
    id: "file-operators",
    text: "File search understands kind:pdf, ext:md, in:~/Documents and modified:<7d.",
  },
  {
    id: "windows",
    text: "Window commands snap the front window to halves, thirds or quarters, or move it to another display.",
  },
  {
    id: "emoji",
    text: "Search Emoji & Symbols finds emoji by name and pastes them in any skin tone.",
  },
  { id: "timers", text: "Type “timer 10m tea” to start a timer without opening anything." },
  {
    id: "color-picker",
    text: "Pick Color picks any pixel on screen and converts it to HEX, RGB, HSL or OKLCH.",
  },
  {
    id: "widgets",
    text: "Press ↑ from the first result to reach the widget row; its Edit tile customizes it.",
  },
  {
    id: "desktop-widgets",
    text: "In Customize Widgets, D pins the selected widget to the desktop and K adds it to the dock.",
  },
  {
    id: "deep-links",
    text: "Copy Deep Link ([mod+Shift+.]) gives a spellbar:// link that runs a command from anywhere.",
  },
  {
    id: "cli",
    text: "In a terminal, “spellbar choose” turns lines from stdin into a list to pick from.",
  },
  {
    id: "scripts",
    text: "A script with a @spellbar. comment header becomes a command; folders of scripts are followed live.",
  },
  {
    id: "fallbacks",
    text: "When nothing matches, fallback commands such as web search take your text; reorder them in Settings.",
  },
  {
    id: "privacy",
    text: "Privacy Dashboard shows what each plugin may do, what it did, and lets you revoke it.",
  },
  {
    id: "plugins",
    text: "Plugins ask before they use a permission the first time; Settings › Extensions changes your answers.",
  },
  {
    id: "config",
    text: "Settings are plain TOML files in one folder: edit them by hand and Spellbar picks the changes up.",
  },
];

/** The tip after `last` (the first when there is none). */
export function nextTip(last: string | undefined): Tip {
  const index = TIPS.findIndex((tip) => tip.id === last);
  return TIPS[(index + 1) % TIPS.length] ?? (TIPS[0] as Tip);
}

/** A tip other than `last`, picked with `random` (0 ≤ value < 1). */
export function randomTip(last: string | undefined, random: number): Tip {
  const others = TIPS.filter((tip) => tip.id !== last);
  return (
    others[Math.min(others.length - 1, Math.floor(random * others.length))] ?? (TIPS[0] as Tip)
  );
}

/** The same tip all day: the day's number since the epoch picks it. */
export function tipOfTheDay(date: Date): Tip {
  const day = Math.floor(
    Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000,
  );
  return TIPS[day % TIPS.length] ?? (TIPS[0] as Tip);
}
