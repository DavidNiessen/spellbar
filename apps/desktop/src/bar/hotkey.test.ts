import { describe, expect, it } from "vitest";
import { chordFromEvent, hotkeyKey, hotkeyShortcut } from "./hotkey";

function press(code: string, key: string, modifiers: Partial<KeyboardEventInit> = {}) {
  return new KeyboardEvent("keydown", { code, key, ...modifiers });
}

describe("hotkeys", () => {
  it("names keys by their physical position", () => {
    expect(hotkeyKey("KeyT")).toBe("T");
    expect(hotkeyKey("Digit4")).toBe("4");
    expect(hotkeyKey("F12")).toBe("F12");
    expect(hotkeyKey("F25")).toBeNull();
    expect(hotkeyKey("ArrowUp")).toBe("Up");
    expect(hotkeyKey("Minus")).toBe("-");
    expect(hotkeyKey("IntlBackslash")).toBeNull();
  });

  it("records chords in canonical order whatever the layout types", () => {
    // Alt+Shift+T types "Ŧ" on some layouts; the chord still names T.
    const event = press("KeyT", "Ŧ", { shiftKey: true, altKey: true, ctrlKey: true });
    expect(chordFromEvent(event, "linux")).toBe("Ctrl+Alt+Shift+T");
    expect(chordFromEvent(press("Space", " ", { metaKey: true }), "linux")).toBe("Super+Space");
    expect(chordFromEvent(press("KeyK", "k", { metaKey: true }), "macos")).toBe("Cmd+K");
    // A modifier alone is no chord yet.
    expect(chordFromEvent(press("ControlLeft", "Control", { ctrlKey: true }), "linux")).toBeNull();
  });

  it("draws chords with the shortcut notation of key caps", () => {
    expect(hotkeyShortcut("Ctrl+Alt+T")).toBe("ctrl+alt+t");
    expect(hotkeyShortcut("Super+Up")).toBe("meta+arrowup");
    expect(hotkeyShortcut("Cmd+Space")).toBe("meta+space");
  });
});
