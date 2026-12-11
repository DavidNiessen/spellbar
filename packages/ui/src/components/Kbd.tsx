import type { Platform } from "../platform";
import { parseShortcut, shortcutKeys } from "../shortcuts";
import styles from "./Kbd.module.css";

export interface KbdProps {
  /** A shortcut string such as `mod+shift+f`. */
  shortcut: string;
  platform: Platform;
  className?: string;
}

/** How screen readers should say the symbols. */
const SPOKEN: Record<string, string> = {
  "⌃": "Control",
  "⌥": "Option",
  "⇧": "Shift",
  "⌘": "Command",
  "↵": "Return",
  "⌫": "Delete",
  "⌦": "Forward Delete",
  "⇥": "Tab",
  "↑": "Up Arrow",
  "↓": "Down Arrow",
  "←": "Left Arrow",
  "→": "Right Arrow",
};

/** Key caps for a shortcut, labelled for screen readers. */
export function Kbd({ shortcut, platform, className }: KbdProps) {
  const parsed = parseShortcut(shortcut);
  if (!parsed) return null;
  const keys = shortcutKeys(parsed, platform);
  return (
    <span
      className={[styles.shortcut, className].filter(Boolean).join(" ")}
      role="img"
      aria-label={keys.map((key) => SPOKEN[key] ?? key).join(" ")}
    >
      {keys.map((key) => (
        <kbd key={key} className={styles.key}>
          {key}
        </kbd>
      ))}
    </span>
  );
}
