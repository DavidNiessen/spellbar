import type { Platform } from "@spellbar/ui";

/**
 * Global hotkeys travel as canonical text such as `Ctrl+Alt+T`: modifiers in the order Ctrl,
 * Alt, Shift, Super (Cmd on macOS), then one key. The main process parses and checks them;
 * this module only records them from key presses and draws them.
 */

/** The canonical names of the keys a hotkey may use, by `KeyboardEvent.code`. */
const NAMED_KEYS: Record<string, string> = {
  Space: "Space",
  Enter: "Enter",
  NumpadEnter: "Enter",
  Tab: "Tab",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  Escape: "Escape",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Backquote: "`",
};

const MODIFIER_KEYS = new Set(["Control", "Alt", "Shift", "Meta", "OS", "AltGraph"]);

/** The key's canonical name, from the physical key so layouts and modifiers don't change it. */
export function hotkeyKey(code: string): string | null {
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return letter[1] ?? null;
  const digit = /^(?:Digit|Numpad)(\d)$/.exec(code);
  if (digit) return digit[1] ?? null;
  if (/^F([1-9]|1\d|2[0-4])$/.test(code)) return code;
  return NAMED_KEYS[code] ?? null;
}

/** Whether the key is a modifier, which a chord is still being built with. */
export function isModifierKey(key: string): boolean {
  return MODIFIER_KEYS.has(key);
}

/** The modifier flag each modifier key sets. */
const MODIFIER_FLAGS: Record<string, "ctrlKey" | "altKey" | "shiftKey" | "metaKey"> = {
  Control: "ctrlKey",
  Alt: "altKey",
  Shift: "shiftKey",
  Meta: "metaKey",
  OS: "metaKey",
};

/**
 * The modifiers held, in canonical order and spelling. For the press or release of a
 * modifier key (`type` set), that key itself counts as held or released: some engines (WebKitGTK)
 * report the flags as they were before the event, so releasing Ctrl still says Ctrl is held.
 */
export function heldModifiers(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">,
  platform: Platform,
  type?: "keydown" | "keyup",
): string[] {
  const flags = {
    ctrlKey: event.ctrlKey,
    altKey: event.altKey,
    shiftKey: event.shiftKey,
    metaKey: event.metaKey,
  };
  const flag = MODIFIER_FLAGS[event.key];
  if (type && flag) flags[flag] = type === "keydown";
  const held: string[] = [];
  if (flags.ctrlKey) held.push("Ctrl");
  if (flags.altKey) held.push("Alt");
  if (flags.shiftKey) held.push("Shift");
  if (flags.metaKey) held.push(platform === "macos" ? "Cmd" : "Super");
  return held;
}

/** The chord a key press makes, such as `Ctrl+Alt+T`; `null` for a modifier or unknown key. */
export function chordFromEvent(
  event: Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">,
  platform: Platform,
): string | null {
  if (isModifierKey(event.key)) return null;
  const key = hotkeyKey(event.code);
  if (!key) return null;
  return [...heldModifiers(event, platform), key].join("+");
}

const SHORTCUT_KEYS: Record<string, string> = {
  Up: "arrowup",
  Down: "arrowdown",
  Left: "arrowleft",
  Right: "arrowright",
  Space: "space",
};

/** A hotkey in the shortcut notation key caps are drawn from (`ctrl+alt+t`). */
export function hotkeyShortcut(hotkey: string): string {
  return hotkey
    .split("+")
    .map((token) => {
      switch (token) {
        case "Cmd":
        case "Super":
          return "meta";
        default:
          return SHORTCUT_KEYS[token] ?? token.toLowerCase();
      }
    })
    .join("+");
}
