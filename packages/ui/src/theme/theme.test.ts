import { afterEach, describe, expect, it, vi } from "vitest";
import { applyLook, currentLook, resolveTheme, THEME_FADE_MS } from "./apply";
import { BUILTIN_THEMES, DEFAULT_THEME } from "./builtin";
import { contrastRatio, parseColor, toCss, toHex } from "./color";
import { appearanceFor, type ThemeFile } from "./format";
import { themeTokens } from "./tokens";
import { contrastResults, readTheme, validateTheme } from "./validate";

function theme(overrides: Partial<ThemeFile> = {}): ThemeFile {
  return structuredClone({ ...DEFAULT_THEME, id: "acme.test", ...overrides }) as ThemeFile;
}

describe("colors", () => {
  it("reads hex and rgb() in both syntaxes", () => {
    expect(parseColor("#fff")).toEqual({ r: 255, g: 255, b: 255, a: 1 });
    expect(parseColor("#11223380")).toEqual({ r: 17, g: 34, b: 51, a: 128 / 255 });
    expect(parseColor("rgb(30 30 34 / 0.97)")).toEqual({ r: 30, g: 30, b: 34, a: 0.97 });
    expect(parseColor("rgba(10, 20, 30, 50%)")).toEqual({ r: 10, g: 20, b: 30, a: 0.5 });
    expect(parseColor("rgb(100% 0% 0%)")).toEqual({ r: 255, g: 0, b: 0, a: 1 });
  });

  it("refuses what is not a theme color", () => {
    for (const text of ["red", "#12", "rgb(300 0 0)", "rgb(1 2)", "url(x)", "rgb(0 0 0 / 2)"]) {
      expect(parseColor(text)).toBeNull();
    }
  });

  it("writes colors back and measures contrast like WCAG", () => {
    expect(toHex({ r: 255, g: 0, b: 16, a: 1 })).toBe("#ff0010");
    expect(toCss({ r: 0, g: 0, b: 0, a: 0.5 })).toBe("rgb(0 0 0 / 0.5)");
    const black = parseColor("#000") ?? expect.fail();
    const white = parseColor("#fff") ?? expect.fail();
    expect(contrastRatio(black, white)).toBeCloseTo(21, 5);
    expect(contrastRatio(parseColor("#767676") ?? black, white)).toBeCloseTo(4.54, 2);
  });
});

describe("validation", () => {
  it("accepts every built-in theme without a warning", () => {
    for (const builtin of BUILTIN_THEMES) {
      expect({ id: builtin.id, problems: validateTheme(builtin).problems }).toEqual({
        id: builtin.id,
        problems: [],
      });
    }
  });

  it("names the path of every shape problem", () => {
    const { theme: read, problems } = validateTheme({
      format: 2,
      id: "Not An ID",
      name: "",
      version: "1",
      author: "A",
      extra: true,
      colors: { light: { panel: "nope", text: "#000", accent: "#00f", glow: "#fff" }, sepia: {} },
      radius: { panel: 99 },
      font: { family: "Inter; } body { color: red", size: 30 },
      vibrancy: 2,
      density: "cozy",
    });
    expect(read).toBeNull();
    expect(problems.map((problem) => problem.path)).toEqual([
      "extra",
      "format",
      "name",
      "id",
      "version",
      "colors.light.textSecondary",
      "colors.light.panel",
      "colors.light.glow",
      "colors.sepia",
      "radius.panel",
      "font.size",
      "font.family",
      "vibrancy",
      "density",
    ]);
    expect(problems.every((problem) => problem.severity === "error")).toBe(true);
  });

  it("refuses unreadable text and warns about weak contrast", () => {
    expect(readTheme("{").problems[0]?.message).toMatch(/^not JSON/);
    const weak = theme({
      colors: {
        light: {
          panel: "#ffffff",
          text: "#111111",
          textSecondary: "#7f7f7f",
          accent: "#ffcc00",
        },
      },
    });
    const { theme: read, problems } = validateTheme(weak);
    expect(read).not.toBeNull();
    expect(problems).toEqual([
      {
        severity: "warning",
        path: "colors.light.textSecondary",
        message: "Secondary Text on the panel is 4.00:1; WCAG AA asks for 4.5:1",
      },
      expect.objectContaining({ severity: "warning", path: "colors.light.textSecondary" }),
      expect.objectContaining({
        severity: "warning",
        path: "colors.light.textTertiary",
        message: expect.stringContaining("on the panel"),
      }),
      expect.objectContaining({
        severity: "warning",
        path: "colors.light.textTertiary",
        message: expect.stringContaining("on the selection"),
      }),
      expect.objectContaining({ severity: "warning", path: "colors.light.placeholder" }),
      expect.objectContaining({ severity: "warning", path: "colors.light.accent" }),
    ]);
  });

  it("refuses text that cannot be read", () => {
    const { theme: read, problems } = validateTheme(
      theme({
        colors: {
          dark: { panel: "#202020", text: "#555555", textSecondary: "#cccccc", accent: "#8b7bff" },
        },
      }),
    );
    expect(read).toBeNull();
    expect(problems[0]).toMatchObject({
      severity: "error",
      path: "colors.dark.text",
      message: expect.stringMatching(/^Text on the panel is 2\.\d\d:1; needs 4\.5:1$/),
    });
  });

  it("holds high-contrast themes to AAA", () => {
    const high = theme({ highContrast: true });
    const { theme: read, problems } = validateTheme(high);
    expect(read).toBeNull();
    expect(problems.some((problem) => /needs 7:1$/.test(problem.message))).toBe(true);
    const results = contrastResults(BUILTIN_THEMES[1] as ThemeFile, "dark");
    expect(results.every((result) => result.level === "pass")).toBe(true);
    expect(results.find((result) => result.role === "text")?.ratio).toBeGreaterThanOrEqual(7);
  });
});

describe("tokens", () => {
  it("match the default tokens of tokens.css for the default theme", () => {
    const dark = themeTokens(DEFAULT_THEME, "dark") ?? expect.fail();
    expect(dark.panel).toBe("rgb(30 30 34 / 0.97)");
    expect(dark["panel-translucent"]).toBe("rgb(30 30 34 / 0.62)");
    expect(dark["text-md"]).toBe("14px");
    expect(dark["radius-lg"]).toBe("14px");
    expect(dark["bar-row-height"]).toBe("44px");
    expect(dark["font-sans"]).toMatch(/^system-ui/);
  });

  it("derive the roles a palette leaves out and follow density, font and radius", () => {
    const tokens =
      themeTokens(
        theme({
          colors: {
            dark: {
              panel: "#101010",
              text: "#ffffff",
              textSecondary: "#bbbbbb",
              accent: "#3399ff",
            },
          },
          font: { family: "Inter", size: 13 },
          radius: { panel: 6, control: 2 },
          density: "compact",
          vibrancy: 0,
        }),
        "light",
      ) ?? expect.fail();
    expect(tokens["row-selected"]).toBe("rgb(255 255 255 / 0.1)");
    expect(tokens["accent-contrast"]).toBe("#000000");
    expect(tokens["panel-translucent"]).toBe("#101010");
    expect(tokens["font-sans"]).toMatch(/^Inter, system-ui/);
    expect(tokens["text-xs"]).toBe("11px");
    expect(tokens["radius-sm"]).toBe("0px");
    expect(tokens["bar-row-height"]).toBe("36px");
  });

  it("show a single-appearance theme whatever is asked", () => {
    const midnight = BUILTIN_THEMES.find((entry) => entry.id === "spellbar.midnight");
    expect(midnight && appearanceFor(midnight, "light")).toBe("dark");
  });
});

describe("applying", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    document.documentElement.removeAttribute("style");
  });

  const stubMedia = (matching: string[]) => {
    const listeners: (() => void)[] = [];
    vi.stubGlobal(
      "matchMedia",
      vi.fn((query: string) => ({
        matches: matching.includes(query),
        addEventListener: (_: string, listener: () => void) => listeners.push(listener),
        removeEventListener: vi.fn(),
      })),
    );
    return listeners;
  };

  it("writes the theme's tokens, appearance and density on the root", () => {
    stubMedia(["(prefers-color-scheme: light)"]);
    const root = document.documentElement;
    const stop = applyLook(
      { preference: "system", reduceMotion: true, theme: DEFAULT_THEME },
      root,
    );
    expect(root.dataset.theme).toBe("light");
    expect(root.dataset.density).toBe("comfortable");
    expect(root.dataset.reduceMotion).toBe("");
    expect(root.style.getPropertyValue("--g-panel")).toBe("rgb(250 250 252 / 0.97)");
    stop();
    const midnight = resolveTheme("spellbar.midnight", null);
    applyLook({ preference: "light", reduceMotion: false, theme: midnight }, root);
    expect(root.dataset.theme).toBe("dark");
    expect(root.dataset.density).toBe("compact");
    expect(root.dataset.reduceMotion).toBeUndefined();
    expect(root.style.getPropertyValue("--g-accent")).toBe("#38bdf8");
  });

  it("uses high contrast for the default theme when the system asks for more contrast", () => {
    stubMedia(["(prefers-contrast: more)"]);
    expect(
      currentLook({ preference: "dark", reduceMotion: false, theme: DEFAULT_THEME }).theme.id,
    ).toBe("spellbar.high-contrast");
  });

  it("keeps the system's colors under forced colors", () => {
    stubMedia(["(forced-colors: active)"]);
    const root = document.documentElement;
    applyLook({ preference: "dark", reduceMotion: false, theme: DEFAULT_THEME }, root);
    expect(root.style.getPropertyValue("--g-panel")).toBe("");
    expect(root.style.getPropertyValue("--g-text-md")).toBe("14px");
  });

  it("fades the colors over only when motion is allowed", () => {
    vi.useFakeTimers();
    stubMedia([]);
    const root = document.documentElement;
    const look = { preference: "dark", reduceMotion: false, theme: DEFAULT_THEME } as const;
    applyLook(look, root, { transition: true });
    expect(root.dataset.themeSwitching).toBe("");
    vi.advanceTimersByTime(THEME_FADE_MS + 100);
    expect(root.dataset.themeSwitching).toBeUndefined();
    applyLook({ ...look, reduceMotion: true }, root, { transition: true });
    expect(root.dataset.themeSwitching).toBeUndefined();
    stubMedia(["(prefers-reduced-motion: reduce)"]);
    applyLook(look, root, { transition: true });
    expect(root.dataset.themeSwitching).toBeUndefined();
    vi.useRealTimers();
  });

  it("falls back to a built-in theme when a file cannot be used", () => {
    expect(resolveTheme("acme.broken", "{").id).toBe("spellbar.default");
    expect(resolveTheme("spellbar.paper", "{").id).toBe("spellbar.paper");
    expect(resolveTheme("acme.ok", JSON.stringify(theme({ id: "acme.ok" }))).id).toBe("acme.ok");
  });
});
