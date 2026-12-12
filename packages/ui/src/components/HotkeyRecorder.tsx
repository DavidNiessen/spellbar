import { type KeyboardEvent, useState } from "react";
import { chordFromEvent, heldModifiers, hotkeyShortcut, isModifierKey } from "../hotkey";
import type { Platform } from "../platform";
import styles from "./HotkeyRecorder.module.css";
import { Kbd } from "./Kbd";

export interface HotkeyRecorderProps {
  /** Attributes for the control, such as an ID, ARIA attributes, focus handlers. */
  control?: Record<string, unknown>;
  /** Accessible name: the field's title. */
  label: string;
  /** The recorded chord, such as `Ctrl+Alt+T`, or empty. */
  value: string;
  placeholder: string | null;
  required: boolean;
  platform: Platform;
  onChange(value: string): void;
}

/**
 * Records a key chord: focus it and press the chord. Modifiers show while they are held,
 * Backspace or Delete clears the chord, and Tab, Escape (go back) and ↵ / ⌘↵ (save) keep
 * their meaning around it (a form, a table), so they reach it instead of being recorded.
 * Shared by the bar's forms and the settings window.
 */
export function HotkeyRecorder({
  control,
  label,
  value,
  placeholder,
  required,
  platform,
  onChange,
}: HotkeyRecorderProps) {
  const attributes = control ?? {};
  const [held, setHeld] = useState<string[]>([]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey;
    const formKey =
      (event.key === "Tab" && plain) ||
      (event.key === "Escape" && plain && !event.shiftKey) ||
      (event.key === "Enter" && (plain || (mod && !event.altKey))) ||
      // Leaving to root search (shift or mod + Escape) is the form's too.
      (event.key === "Escape" && (event.shiftKey || mod));
    if (formKey) {
      setHeld([]);
      return;
    }
    // Everything else is recorded and must not run shortcuts of the bar.
    event.preventDefault();
    event.stopPropagation();
    if (isModifierKey(event.key)) {
      setHeld(heldModifiers(event.nativeEvent, platform, "keydown"));
      return;
    }
    if ((event.key === "Backspace" || event.key === "Delete") && plain && !event.shiftKey) {
      setHeld([]);
      onChange("");
      return;
    }
    const chord = chordFromEvent(event.nativeEvent, platform);
    if (chord) {
      setHeld([]);
      onChange(chord);
    }
  };

  const onKeyUp = (event: KeyboardEvent<HTMLDivElement>) => {
    if (isModifierKey(event.key)) setHeld(heldModifiers(event.nativeEvent, platform, "keyup"));
  };

  let shown: React.ReactNode;
  if (held.length) {
    shown = <span className={styles.recording}>{`${held.join(" + ")} + …`}</span>;
  } else if (value) {
    shown = <Kbd shortcut={hotkeyShortcut(value)} platform={platform} />;
  } else {
    shown = <span className={styles.placeholder}>{placeholder ?? "Press a key combination"}</span>;
  }

  return (
    // biome-ignore lint/a11y/useSemanticElements: no native element records key chords; this is a read-only text box that keys are typed into.
    <div
      {...attributes}
      className={styles.recorder}
      role="textbox"
      tabIndex={0}
      aria-label={label}
      aria-readonly="true"
      aria-required={required || undefined}
      data-recording={held.length ? true : undefined}
      data-hotkey={value || undefined}
      onKeyDown={onKeyDown}
      onKeyUp={onKeyUp}
      onBlur={() => setHeld([])}
    >
      {shown}
    </div>
  );
}
