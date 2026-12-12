import type { Platform } from "./platform";

/**
 * Keyboard shortcuts are written as `+`-separated, case-insensitive tokens, such as
 * `mod+shift+f` or `Enter`. `mod` is Cmd on macOS and Ctrl elsewhere.
 */
export interface Shortcut {
  mod: boolean;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  /** The non-modifier key, lowercased (`"enter"`, `"f"`, `"arrowup"`). */
  key: string;
}

const MODIFIERS = new Set([
  "mod",
  "cmd",
  "command",
  "meta",
  "super",
  "ctrl",
  "control",
  "alt",
  "option",
  "shift",
]);

/** Parses a shortcut string. Returns null when there is no non-modifier key. */
export function parseShortcut(text: string): Shortcut | null {
  const shortcut: Shortcut = {
    mod: false,
    ctrl: false,
    alt: false,
    shift: false,
    meta: false,
    key: "",
  };
  for (const raw of text.split("+")) {
    const token = raw.trim().toLowerCase();
    if (!token) continue;
    switch (token) {
      case "mod":
        shortcut.mod = true;
        break;
      case "cmd":
      case "command":
      case "meta":
      case "super":
        shortcut.meta = true;
        break;
      case "ctrl":
      case "control":
        shortcut.ctrl = true;
        break;
      case "alt":
      case "option":
        shortcut.alt = true;
        break;
      case "shift":
        shortcut.shift = true;
        break;
      default:
        if (shortcut.key) return null;
        shortcut.key = normalizeKey(token);
    }
  }
  return shortcut.key && !MODIFIERS.has(shortcut.key) ? shortcut : null;
}

function normalizeKey(key: string): string {
  switch (key) {
    case "return":
      return "enter";
    case "esc":
      return "escape";
    case "up":
      return "arrowup";
    case "down":
      return "arrowdown";
    case "left":
      return "arrowleft";
    case "right":
      return "arrowright";
    case "space":
      return " ";
    case "del":
      return "delete";
    default:
      return key;
  }
}

/** True when a keyboard event matches the shortcut exactly (no extra modifiers). */
export function matchesShortcut(
  event: KeyboardEvent,
  shortcut: Shortcut,
  platform: Platform,
): boolean {
  const wantMeta = shortcut.meta || (shortcut.mod && platform === "macos");
  const wantCtrl = shortcut.ctrl || (shortcut.mod && platform !== "macos");
  if (event.metaKey !== wantMeta || event.ctrlKey !== wantCtrl) return false;
  if (event.altKey !== shortcut.alt || event.shiftKey !== shortcut.shift) return false;
  const key = event.key.toLowerCase();
  if (key === shortcut.key) return true;
  // With Alt or Shift held, `key` may be a different character; fall back to the physical key.
  const code = event.code.toLowerCase();
  return (
    code === `key${shortcut.key}` ||
    code === `digit${shortcut.key}` ||
    code === PUNCTUATION_CODES[shortcut.key]
  );
}

/** Physical keys of punctuation on a US layout, for shortcuts such as `mod+shift+.`. */
const PUNCTUATION_CODES: Record<string, string> = {
  ".": "period",
  ",": "comma",
  "/": "slash",
  ";": "semicolon",
  "'": "quote",
  "[": "bracketleft",
  "]": "bracketright",
  "\\": "backslash",
  "-": "minus",
  "=": "equal",
  "`": "backquote",
};

/** Names of keys that are words, shared by every platform. */
const KEY_NAMES: Record<string, string> = {
  pageup: "PgUp",
  pagedown: "PgDn",
  home: "Home",
  end: "End",
  insert: "Ins",
};

const MAC_SYMBOLS: Record<string, string> = {
  enter: "↵",
  escape: "esc",
  backspace: "⌫",
  delete: "⌦",
  tab: "⇥",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  " ": "Space",
};

const OTHER_NAMES: Record<string, string> = {
  enter: "↵",
  escape: "Esc",
  backspace: "Backspace",
  delete: "Del",
  tab: "Tab",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  " ": "Space",
};

/** The key caps to draw for a shortcut, in platform order (⌃⌥⇧⌘ on macOS, Ctrl+Alt+Shift elsewhere). */
export function shortcutKeys(shortcut: Shortcut, platform: Platform): string[] {
  const keys: string[] = [];
  const key =
    shortcut.key.length === 1 || /^f\d+$/.test(shortcut.key)
      ? shortcut.key.toUpperCase()
      : (KEY_NAMES[shortcut.key] ?? shortcut.key);
  if (platform === "macos") {
    if (shortcut.ctrl) keys.push("⌃");
    if (shortcut.alt) keys.push("⌥");
    if (shortcut.shift) keys.push("⇧");
    if (shortcut.meta || shortcut.mod) keys.push("⌘");
    keys.push(MAC_SYMBOLS[shortcut.key] ?? key);
  } else {
    if (shortcut.ctrl || shortcut.mod) keys.push("Ctrl");
    if (shortcut.meta) keys.push(platform === "windows" ? "Win" : "Super");
    if (shortcut.alt) keys.push("Alt");
    if (shortcut.shift) keys.push("Shift");
    keys.push(OTHER_NAMES[shortcut.key] ?? key);
  }
  return keys;
}
