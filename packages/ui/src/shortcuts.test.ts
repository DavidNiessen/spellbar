import { describe, expect, it } from "vitest";
import { matchesShortcut, parseShortcut, shortcutKeys } from "./shortcuts";

function key(init: KeyboardEventInit & { key: string; code?: string }) {
  return new KeyboardEvent("keydown", init);
}

describe("parseShortcut", () => {
  it("parses modifiers and keys case-insensitively", () => {
    expect(parseShortcut("mod+Shift+F")).toEqual({
      mod: true,
      ctrl: false,
      alt: false,
      shift: true,
      meta: false,
      key: "f",
    });
    expect(parseShortcut("Enter")?.key).toBe("enter");
    expect(parseShortcut("ctrl+esc")?.key).toBe("escape");
  });

  it("rejects shortcuts without exactly one key", () => {
    expect(parseShortcut("mod+shift")).toBeNull();
    expect(parseShortcut("a+b")).toBeNull();
    expect(parseShortcut("")).toBeNull();
  });
});

describe("matchesShortcut", () => {
  const paste = parseShortcut("mod+enter");
  if (!paste) throw new Error("parse failed");

  it("maps mod to Cmd on macOS and Ctrl elsewhere", () => {
    expect(matchesShortcut(key({ key: "Enter", metaKey: true }), paste, "macos")).toBe(true);
    expect(matchesShortcut(key({ key: "Enter", ctrlKey: true }), paste, "macos")).toBe(false);
    expect(matchesShortcut(key({ key: "Enter", ctrlKey: true }), paste, "linux")).toBe(true);
  });

  it("requires the exact modifier set", () => {
    expect(
      matchesShortcut(key({ key: "Enter", ctrlKey: true, shiftKey: true }), paste, "linux"),
    ).toBe(false);
  });

  it("falls back to the physical key when a modifier changes the character", () => {
    const reveal = parseShortcut("mod+shift+f");
    if (!reveal) throw new Error("parse failed");
    expect(
      matchesShortcut(
        key({ key: "F", code: "KeyF", metaKey: true, shiftKey: true }),
        reveal,
        "macos",
      ),
    ).toBe(true);
  });

  it("finds punctuation by its physical key when Shift changes it", () => {
    const link = parseShortcut("mod+shift+.");
    if (!link) throw new Error("parse failed");
    expect(
      matchesShortcut(
        key({ key: ">", code: "Period", ctrlKey: true, shiftKey: true }),
        link,
        "linux",
      ),
    ).toBe(true);
    expect(
      matchesShortcut(
        key({ key: "<", code: "Comma", ctrlKey: true, shiftKey: true }),
        link,
        "linux",
      ),
    ).toBe(false);
  });
});

describe("shortcutKeys", () => {
  const reveal = parseShortcut("mod+shift+f");
  if (!reveal) throw new Error("parse failed");

  it("uses symbols in macOS order", () => {
    expect(shortcutKeys(reveal, "macos")).toEqual(["⇧", "⌘", "F"]);
  });

  it("uses names elsewhere", () => {
    expect(shortcutKeys(reveal, "windows")).toEqual(["Ctrl", "Shift", "F"]);
  });

  it("spells function and navigation keys", () => {
    const f5 = parseShortcut("alt+f5");
    const pageUp = parseShortcut("meta+pageup");
    if (!f5 || !pageUp) throw new Error("parse failed");
    expect(shortcutKeys(f5, "linux")).toEqual(["Alt", "F5"]);
    expect(shortcutKeys(pageUp, "linux")).toEqual(["Super", "PgUp"]);
  });
});
