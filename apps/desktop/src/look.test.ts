import { readTheme } from "@spellbar/ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockThemes, MOCK_MARKET_THEMES } from "./ipc/mockThemes";
import { followLook, type LookSettings } from "./look";

function stubMedia(matching: string[]) {
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches: matching.includes(query),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
}

function source(files: Record<string, string>) {
  const lookListeners = new Set<(look: LookSettings) => void>();
  const themeListeners = new Set<() => void>();
  return {
    files,
    themeSource: vi.fn(async (id: string) => files[id] ?? null),
    onLookChanged: (listener: (look: LookSettings) => void) => {
      lookListeners.add(listener);
      return () => {
        lookListeners.delete(listener);
      };
    },
    onThemesChanged: (listener: () => void) => {
      themeListeners.add(listener);
      return () => {
        themeListeners.delete(listener);
      };
    },
    change: (look: LookSettings) => {
      for (const listener of lookListeners) listener(look);
    },
    themesChanged: () => {
      for (const listener of themeListeners) listener();
    },
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const LAGOON = `${JSON.stringify(MOCK_MARKET_THEMES[0]?.theme)}`;

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("following the look", () => {
  it("paints the injected theme first, then the theme the settings switch to", async () => {
    stubMedia(["(prefers-color-scheme: light)"]);
    const root = document.createElement("div");
    const backend = source({ "acme.lagoon": LAGOON });
    const look: LookSettings = { theme: "system", reduceMotion: false, themeId: "acme.lagoon" };
    const stop = followLook(look, LAGOON, backend, root);
    expect(root.dataset.themeId).toBe("acme.lagoon");
    expect(root.style.getPropertyValue("--g-accent")).toBe("#0f766e");
    expect(backend.themeSource).not.toHaveBeenCalled();

    backend.change({ ...look, themeId: "spellbar.ember", theme: "dark" });
    await settle();
    expect(root.dataset.themeId).toBe("spellbar.ember");
    expect(root.dataset.theme).toBe("dark");
    stop();
  });

  it("reads the theme file again when theme files change", async () => {
    stubMedia([]);
    const root = document.createElement("div");
    const backend = source({ "acme.lagoon": LAGOON });
    const look: LookSettings = { theme: "dark", reduceMotion: false, themeId: "acme.lagoon" };
    const stop = followLook(look, LAGOON, backend, root);
    expect(root.style.getPropertyValue("--g-accent")).toBe("#2dd4bf");

    backend.files["acme.lagoon"] = LAGOON.replace("#2dd4bf", "#22d3ee");
    backend.themesChanged();
    await settle();
    expect(root.style.getPropertyValue("--g-accent")).toBe("#22d3ee");

    // A theme whose file is gone falls back to the default theme.
    delete backend.files["acme.lagoon"];
    backend.themesChanged();
    await settle();
    expect(root.dataset.themeId).toBe("spellbar.default");
    stop();
  });

  it("previews a theme until the settings name it or the preview ends", async () => {
    stubMedia([]);
    const root = document.createElement("div");
    const backend = source({});
    const previews = new Set<(themeId: string | null) => void>();
    const look: LookSettings = { theme: "dark", reduceMotion: true, themeId: "spellbar.default" };
    const stop = followLook(
      look,
      null,
      {
        ...backend,
        onThemePreview: (listener) => {
          previews.add(listener);
          return () => previews.delete(listener);
        },
      },
      root,
    );
    const preview = (themeId: string | null) => {
      for (const listener of previews) listener(themeId);
    };
    preview("spellbar.ember");
    await settle();
    expect(root.dataset.themeId).toBe("spellbar.ember");
    // Closed without a choice: the settings' theme again.
    preview(null);
    await settle();
    expect(root.dataset.themeId).toBe("spellbar.default");

    // Chosen: the settings name it, and a late end of the preview keeps it.
    preview("spellbar.paper");
    await settle();
    backend.change({ ...look, themeId: "spellbar.paper" });
    preview(null);
    await settle();
    expect(root.dataset.themeId).toBe("spellbar.paper");
    stop();
    expect(previews.size).toBe(0);
  });

  it("ignores settings changes that leave the look alone", async () => {
    stubMedia([]);
    const backend = source({});
    const look: LookSettings = { theme: "dark", reduceMotion: false, themeId: "spellbar.default" };
    const stop = followLook(look, null, backend, document.createElement("div"));
    backend.change({ ...look });
    await settle();
    expect(backend.themeSource).not.toHaveBeenCalled();
    stop();
  });
});

describe("the mock themes", () => {
  it("are themes the app accepts without warnings", () => {
    for (const { theme } of MOCK_MARKET_THEMES) {
      const { problems } = readTheme(JSON.stringify(theme));
      expect(problems, theme.id).toEqual([]);
    }
  });

  it("install, list and uninstall like the store", async () => {
    let inUse = "acme.rosewood";
    const themes = createMockThemes({
      inUse: () => inUse,
      forget: () => {
        inUse = "spellbar.default";
      },
    });
    await themes.installTheme("spellbar", "acme.rosewood");
    expect(await themes.themeSource("acme.rosewood")).toContain("Rosewood");
    expect(
      themes.catalogueThemes().find((entry) => entry.id === "acme.rosewood")?.installedHere,
    ).toBe(true);
    await themes.uninstallTheme("acme.rosewood");
    expect(inUse).toBe("spellbar.default");
    expect(await themes.themeSource("acme.rosewood")).toBeNull();
  });
});
