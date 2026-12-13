import {
  BUILTIN_THEMES,
  DEFAULT_THEME_ID,
  HIGH_CONTRAST_THEME_ID,
  readTheme,
  THEME_SCHEMA_URL,
  type ThemeFile,
  themeAppearances,
  themeSwatches,
} from "@spellbar/ui";
import type {
  InstalledThemeInfo,
  StoreTheme,
  StoreThemeDetail,
  SubmissionWritten,
  ThemeFileState,
} from "../settings/types";

/** Rejects like a command does: `{ kind, message }`. */
function invalid(message: string): never {
  throw { kind: "invalidArgument", message };
}

const theme = (fields: Omit<ThemeFile, "$schema" | "format">): ThemeFile => ({
  $schema: THEME_SCHEMA_URL,
  format: 1,
  ...fields,
});

/** Themes of the mock marketplaces that do not ship with the app. */
export const MOCK_MARKET_THEMES: readonly { marketplace: string; theme: ThemeFile }[] = [
  {
    marketplace: "spellbar",
    theme: theme({
      id: "acme.lagoon",
      name: "Lagoon",
      version: "1.1.0",
      author: "Acme",
      description: "Teal water and pale sand, light and dark.",
      license: "MIT",
      colors: {
        light: {
          panel: "#f2fbfb",
          text: "#0b2a2e",
          textSecondary: "#2f5a5e",
          accent: "#0f766e",
        },
        dark: {
          panel: "#0b1f22",
          text: "#e0f4f2",
          textSecondary: "#9cc5c1",
          accent: "#2dd4bf",
        },
      },
      radius: { panel: 18, control: 10 },
      vibrancy: 0.7,
    }),
  },
  {
    marketplace: "spellbar",
    theme: theme({
      id: "acme.rosewood",
      name: "Rosewood",
      version: "0.2.0",
      author: "Acme",
      description: "A light theme in warm pinks with a crimson accent.",
      license: "MIT",
      colors: {
        light: {
          panel: "#fff7f8",
          text: "#3b0d1a",
          textSecondary: "#7a3b4c",
          accent: "#be123c",
        },
      },
    }),
  },
  {
    marketplace: "team",
    theme: theme({
      id: "team.signal",
      name: "Signal",
      version: "1.0.0",
      author: "Platform Team",
      description: "Black, white and signal yellow for people who need the most contrast.",
      license: "MIT",
      highContrast: true,
      colors: {
        dark: {
          panel: "#000000",
          text: "#ffffff",
          textSecondary: "#e5e5e5",
          accent: "#ffd60a",
          border: "#ffffff",
          selection: "#333333",
        },
      },
      radius: { panel: 8, control: 4 },
      font: { size: 15 },
      vibrancy: 0,
    }),
  },
];

const README = (theme: ThemeFile) =>
  `# ${theme.name}\n\n${theme.description ?? ""}\n\n## Appearances\n\n${themeAppearances(theme)
    .map((appearance) => `- ${appearance === "light" ? "Light" : "Dark"}`)
    .join("\n")}\n`;

const text = (theme: ThemeFile) => `${JSON.stringify(theme, null, 2)}\n`;

/** Themes as the mock backends keep them: the user's folder, the store and installs. */
export function createMockThemes(options: {
  /** The ID of the theme in use. */
  inUse(): string;
  /** Puts the default theme in place of one that is gone. */
  forget(id: string): void;
}) {
  // The official marketplace lists the extras that ship with the app too.
  const listed = [
    ...BUILTIN_THEMES.filter(
      (entry) => entry.id !== DEFAULT_THEME_ID && entry.id !== HIGH_CONTRAST_THEME_ID,
    ).map((entry) => ({
      marketplace: "spellbar",
      theme: entry,
    })),
    ...MOCK_MARKET_THEMES,
  ];
  const user = new Map<string, string>([
    [
      "ada.dusk",
      text(
        theme({
          id: "ada.dusk",
          name: "Dusk",
          version: "0.1.0",
          author: "Ada",
          description: "My evening theme.",
          colors: {
            dark: {
              panel: "#1b1530",
              text: "#f1ecff",
              textSecondary: "#b9b0d6",
              accent: "#f0a35e",
            },
          },
          radius: { panel: 16, control: 8 },
        }),
      ),
    ],
  ]);
  const installed: InstalledThemeInfo[] = [
    {
      id: "acme.lagoon",
      version: "1.0.0",
      marketplace: "spellbar",
      source: "Spellbar marketplace",
      pinned: "sha256 7d1a0c92b4e1",
      update: "1.1.0",
      missing: false,
    },
  ];
  const installedText = new Map<string, string>();
  for (const copy of installed) {
    const found = listed.find((entry) => entry.theme.id === copy.id);
    if (found) installedText.set(copy.id, text({ ...found.theme, version: copy.version }));
  }
  const listeners = new Set<() => void>();
  const changed = () =>
    queueMicrotask(() => {
      for (const listener of listeners) listener();
    });

  const storeTheme = (marketplace: string, entry: ThemeFile): StoreTheme => {
    const copy = installed.find((candidate) => candidate.id === entry.id);
    const here = copy?.marketplace === marketplace;
    return {
      marketplace,
      marketplaceTitle: marketplace === "spellbar" ? "Spellbar" : "Team Tools",
      id: entry.id,
      name: entry.name,
      version: entry.version,
      description: entry.description ?? "",
      author: entry.author,
      license: entry.license ?? null,
      highContrast: entry.highContrast === true,
      appearances: themeAppearances(entry),
      swatches: themeSwatches(entry),
      installed: copy?.version ?? null,
      installedHere: here,
      update: here && copy?.version !== entry.version,
      updated: "2026-12-01T09:00:00Z",
    };
  };
  const find = (marketplace: string, id: string) => {
    const found = listed.find(
      (entry) => entry.marketplace === marketplace && entry.theme.id === id,
    );
    if (!found) throw { kind: "notFound", message: `${marketplace} does not list the theme ${id}` };
    return found.theme;
  };
  const file = (id: string, origin: "user" | "installed", source: string): ThemeFileState => {
    const { theme: parsed, problems } = readTheme(source);
    const errors = problems.filter((problem) => problem.severity === "error");
    return {
      id: parsed?.id ?? id,
      origin,
      path:
        origin === "user"
          ? `/home/ada/.config/spellbar/themes/${id}.json`
          : `/home/ada/.local/share/spellbar/themes/${id}/theme.json`,
      text: source,
      problems: errors.map((problem) => `${problem.path}: ${problem.message}`),
    };
  };
  const files = (): ThemeFileState[] => [
    ...[...user].map(([id, source]) => file(id, "user", source)),
    ...[...installedText].map(([id, source]) => file(id, "installed", source)),
  ];

  return {
    /** The themes every marketplace lists, for the store's catalogue. */
    catalogueThemes: (): StoreTheme[] =>
      listed
        .map((entry) => storeTheme(entry.marketplace, entry.theme))
        .sort((a, b) => a.name.localeCompare(b.name)),
    async storeThemeDetail(marketplace: string, id: string): Promise<StoreThemeDetail> {
      const entry = find(marketplace, id);
      return {
        listing: storeTheme(marketplace, entry),
        trust:
          marketplace === "spellbar"
            ? { kind: "official", title: "Spellbar" }
            : { kind: "marketplace", title: "Team Tools" },
        readme: README(entry),
        screenshots: [],
        source:
          marketplace === "spellbar"
            ? `themes/${id}-${entry.version}.json`
            : "https://git.example.com/platform/spellbar-plugins.git",
        text: text(entry),
      };
    },
    async installTheme(marketplace: string, id: string): Promise<InstalledThemeInfo> {
      const entry = find(marketplace, id);
      const index = installed.findIndex((candidate) => candidate.id === id);
      if (index >= 0) installed.splice(index, 1);
      const copy: InstalledThemeInfo = {
        id,
        version: entry.version,
        marketplace,
        source: marketplace === "spellbar" ? "Spellbar marketplace" : "Team Tools marketplace",
        pinned: "sha256 0c4f9e2d81aa",
        update: null,
        missing: false,
      };
      installed.push(copy);
      installedText.set(id, text(entry));
      changed();
      return structuredClone(copy);
    },
    async uninstallTheme(id: string) {
      const index = installed.findIndex((candidate) => candidate.id === id);
      if (index < 0) throw { kind: "failed", message: `The theme ${id} is not installed` };
      installed.splice(index, 1);
      installedText.delete(id);
      if (options.inUse() === id && !user.has(id)) options.forget(id);
      changed();
    },
    async installedThemes(): Promise<InstalledThemeInfo[]> {
      return structuredClone(installed);
    },
    async themeFiles(): Promise<ThemeFileState[]> {
      return files();
    },
    async themeSource(id: string): Promise<string | null> {
      return files().find((entry) => entry.id === id && entry.problems.length === 0)?.text ?? null;
    },
    async saveTheme(source: string, replaces: string | null): Promise<ThemeFileState> {
      const { theme: parsed, problems } = readTheme(source);
      const errors = problems.filter((problem) => problem.severity === "error");
      if (!parsed || errors.length > 0)
        invalid(errors.map((problem) => `${problem.path}: ${problem.message}`).join("\n"));
      if (parsed.id.startsWith("spellbar."))
        invalid(
          `IDs starting with "spellbar." are for themes that ship with Spellbar; give the theme your own, such as "me.${parsed.id.slice(9)}"`,
        );
      user.set(parsed.id, source);
      if (replaces && replaces !== parsed.id) user.delete(replaces);
      changed();
      return file(parsed.id, "user", source);
    },
    async deleteTheme(id: string) {
      if (!user.delete(id)) invalid(`There is no theme ${id} in your themes folder`);
      if (options.inUse() === id && !installedText.has(id)) options.forget(id);
      changed();
    },
    async importTheme(): Promise<string | null> {
      const [first] = MOCK_MARKET_THEMES;
      return first ? text({ ...first.theme, id: "ada.imported", name: "Imported" }) : null;
    },
    async exportTheme(_source: string, fileName: string): Promise<string | null> {
      return `/home/ada/Downloads/${fileName}`;
    },
    async prepareThemeSubmission(
      submission: { theme: string; screenshots: string[] },
      folder: string | null,
    ): Promise<SubmissionWritten | null> {
      const { theme: parsed } = readTheme(submission.theme);
      if (!parsed) invalid("The theme cannot be read");
      if (submission.screenshots.length === 0)
        invalid("A submission needs at least one screenshot");
      const root = folder ?? "/home/ada/code/spellbar";
      return {
        folder: `${root}/themes/${parsed.id}`,
        entry: `{ "id": "${parsed.id}", "source": "themes/${parsed.id}" }`,
      };
    },
    async pickScreenColor(): Promise<string | null> {
      return "#d9480f";
    },
    onThemesChanged(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
