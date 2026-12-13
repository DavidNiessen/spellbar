import { builtinTheme, DEFAULT_THEME, readTheme } from "@spellbar/ui";
import { describe, expect, it } from "vitest";
import {
  changelogFor,
  duplicateTheme,
  freeId,
  galleryThemes,
  readmeFor,
  setAppearance,
  setColor,
  slug,
  themeText,
} from "./editing";
import { cardTheme, themeAction } from "./StoreThemes";
import { drawThemeShot, SHOT_HEIGHT, SHOT_WIDTH } from "./screenshot";

const ember = builtinTheme("spellbar.ember");
if (!ember) throw new Error("Ember ships with the app");

describe("editing themes", () => {
  it("copies a theme under a free ID of the user's", () => {
    expect(slug("Ember Copy!")).toBe("ember-copy");
    expect(freeId("Ember Copy", new Set(["me.ember-copy"]))).toBe("me.ember-copy-2");
    const copy = duplicateTheme(builtinTheme("spellbar.high-contrast") ?? DEFAULT_THEME, new Set());
    expect(copy).toMatchObject({ id: "me.high-contrast-copy", name: "High Contrast Copy" });
    expect(copy.version).toBe("1.0.0");
    expect(copy.highContrast).toBeUndefined();
  });

  it("sets and clears colors and appearances", () => {
    const light = setColor(ember, "light", "hover", "#ff000022");
    expect(light.colors.light?.hover).toBe("#ff000022");
    expect(setColor(light, "light", "hover", "").colors.light?.hover).toBeUndefined();
    const darkOnly = setAppearance(ember, "light", false);
    expect(Object.keys(darkOnly.colors)).toEqual(["dark"]);
    // The last appearance stays.
    expect(setAppearance(darkOnly, "dark", false)).toBe(darkOnly);
    expect(setAppearance(darkOnly, "light", true).colors.light?.panel).toBe(
      DEFAULT_THEME.colors.light?.panel,
    );
  });

  it("writes the file with its keys in order, and reads back the same theme", () => {
    const text = themeText({ ...ember, density: "compact" });
    expect(Object.keys(JSON.parse(text)).slice(0, 4)).toEqual(["$schema", "format", "id", "name"]);
    expect(text.endsWith("}\n")).toBe(true);
    expect(readTheme(text).theme).toMatchObject({ id: "spellbar.ember", density: "compact" });
  });

  it("lists the user's themes over installed and built-in ones, and broken files apart", () => {
    const mine = themeText({ ...ember, name: "My Ember" });
    const { themes, broken } = galleryThemes([
      {
        id: "spellbar.ember",
        origin: "user",
        path: "/c/spellbar.ember.json",
        text: mine,
        problems: [],
      },
      { id: "broken", origin: "user", path: "/c/broken.json", text: "{", problems: ["not JSON"] },
    ]);
    expect(themes.find((entry) => entry.theme.id === "spellbar.ember")).toMatchObject({
      kind: "user",
      theme: { name: "My Ember" },
    });
    expect(themes.filter((entry) => entry.theme.id === "spellbar.ember")).toHaveLength(1);
    expect(broken).toEqual([{ id: "broken", path: "/c/broken.json", problems: ["not JSON"] }]);
  });

  it("starts a submission's README and changelog", () => {
    expect(readmeFor(ember)).toContain("# Ember");
    expect(changelogFor(ember, new Date("2026-12-13T00:00:00Z"))).toBe(
      `# Changelog\n\n## ${ember.version} (2026-12-13)\n\n- First version.\n`,
    );
  });
});

describe("store screenshots", () => {
  it("draw the bar and a form in the theme's colors", () => {
    const calls: string[] = [];
    const context = new Proxy(
      { measureText: (text: string) => ({ width: text.length * 7 }) },
      {
        get: (target, key) =>
          key in target ? target[key as keyof typeof target] : () => calls.push(String(key)),
        set: (_target, key, value) => {
          if (key === "fillStyle") calls.push(`fill ${value}`);
          return true;
        },
      },
    );
    const texts: string[] = [];
    const canvas = {
      width: 0,
      height: 0,
      getContext: () =>
        new Proxy(context, {
          get: (target, key) =>
            key === "fillText" ? (text: string) => texts.push(text) : Reflect.get(target, key),
        }),
    } as unknown as HTMLCanvasElement;
    expect(drawThemeShot(canvas, ember, "dark", "macos")).toBe(true);
    expect([canvas.width, canvas.height]).toEqual([SHOT_WIDTH, SHOT_HEIGHT]);
    expect(texts).toEqual(
      expect.arrayContaining(["Copied to clipboard", "Create Event", "Location is required", "⌘K"]),
    );
    expect(calls).toContain("fill rgba(255, 138, 76, 1)");
  });
});

describe("themes in the store", () => {
  const listing = {
    marketplace: "spellbar",
    marketplaceTitle: "Spellbar",
    id: "spellbar.ember",
    name: "Ember",
    version: ember.version,
    description: "",
    author: "Spellbar",
    license: "MIT",
    highContrast: false,
    appearances: ["light", "dark"],
    swatches: [
      ["#fff", "#111", "#f97316", "#111"],
      ["#111", "#eee", "#fb923c", "#333"],
    ],
    installed: null,
    installedHere: false,
    update: false,
    updated: null,
  };

  it("offer installs only for themes that do not ship, or are newer than the shipped one", () => {
    expect(themeAction(listing)).toBeNull();
    expect(themeAction({ ...listing, version: "9.0.0" })).toBe("install");
    expect(themeAction({ ...listing, id: "acme.ember" })).toBe("install");
    expect(themeAction({ ...listing, installed: "1.0.0", update: true })).toBe("update");
  });

  it("draw cards from the catalogue's colors", () => {
    const card = cardTheme(listing);
    expect(card.colors.dark).toMatchObject({ panel: "#111", accent: "#fb923c", selection: "#333" });
    expect(card.colors.light?.selection).toBeUndefined();
  });
});
