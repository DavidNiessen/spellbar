import type {
  InstalledPlugin,
  StoreCapability,
  StoreCatalogue,
  StoreDetail,
  StoreListing,
  StoreMarketplace,
  StorePlan,
  StoreTarget,
} from "../settings/types";
import { MOCK_NOW } from "./mockPrivacy";

const HOUR = 3_600_000;

const capability = (key: string, summary: string, warning = false): StoreCapability => ({
  key,
  summary,
  warning,
});

/** A plugin of the mock store, every version it has. */
interface MockPlugin {
  marketplace: string;
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  categories: string[];
  featured: boolean;
  capabilities: StoreCapability[];
  readme: string;
  revoked?: string;
}

const README = (name: string, text: string) =>
  `# ${name}\n\n${text}\n\n## Commands\n\n- **Search** finds what you need.\n- **Copy** puts it on the clipboard.\n\n## Privacy\n\nNothing leaves your computer except the requests listed under *What it can do*.\n`;

function mockPlugins(): MockPlugin[] {
  return [
    {
      marketplace: "spellbar",
      id: "acme.weather",
      name: "Weather",
      version: "1.1.0",
      description: "The forecast for where you are, in root search and the menu bar.",
      author: "Acme",
      categories: ["productivity"],
      featured: true,
      capabilities: [
        capability("clipboard", "Write to the clipboard"),
        capability("network", "Connect to api.open-meteo.com"),
      ],
      readme: README("Weather", "Today's forecast and the week ahead, without an account."),
    },
    {
      marketplace: "spellbar",
      id: "spellbar.github",
      name: "GitHub",
      version: "2.0.0",
      description: "Search issues and pull requests, open repositories, copy links.",
      author: "Spellbar",
      categories: ["developer-tools"],
      featured: true,
      capabilities: [
        capability("network", "Connect to api.github.com"),
        capability("secrets", "Keep a token in the system's credential store"),
      ],
      readme: README("GitHub", "Your issues, pull requests and repositories in the bar."),
    },
    {
      marketplace: "spellbar",
      id: "acme.colors",
      name: "Color Tools",
      version: "0.3.0",
      description: "Convert colors between HEX, RGB and OKLCH and copy them.",
      author: "Acme",
      categories: ["design-tools"],
      featured: false,
      capabilities: [capability("clipboard", "Write to the clipboard")],
      readme: README("Color Tools", "Paste a color in any notation and pick another."),
    },
    {
      marketplace: "team",
      id: "team.deploy",
      name: "Deploy",
      version: "1.4.0",
      description: "Deploy the team's services from the bar.",
      author: "Platform Team",
      categories: ["developer-tools"],
      featured: false,
      capabilities: [capability("shell", "Run kubectl", true)],
      readme: README("Deploy", "Pick a service and an environment, then confirm."),
    },
  ];
}

function mockMarketplaces(): StoreMarketplace[] {
  return [
    {
      name: "spellbar",
      title: "Spellbar",
      description: "Reviewed plugins, built and signed by Spellbar.",
      owner: "Spellbar",
      source: "https://davidniessen.github.io/spellbar/extensions/index.json",
      official: true,
      plugins: 3,
      commit: "3f9c2e1a7b5d",
      fetchedAt: MOCK_NOW - HOUR,
      problems: [],
      autoUpdate: false,
    },
    {
      name: "team",
      title: "Team Tools",
      description: "Plugins of our platform team.",
      owner: "Platform Team",
      source: "https://git.example.com/platform/spellbar-plugins.git",
      official: false,
      plugins: 1,
      commit: "9a8b7c6d5e4f",
      fetchedAt: MOCK_NOW - 5 * HOUR,
      problems: [],
      autoUpdate: true,
    },
  ];
}

/** The store of the mock settings backend: two marketplaces, one plugin with an update. */
export function createMockStore() {
  const plugins = mockPlugins();
  const marketplaces = mockMarketplaces();
  const installed: InstalledPlugin[] = [
    {
      id: "acme.weather",
      version: "1.0.0",
      marketplace: "spellbar",
      source: "Spellbar marketplace",
      pinned: "sha256 5d41402abc4b",
      update: "1.1.0",
      revoked: null,
      missing: false,
    },
  ];
  /** What each installed plugin was allowed, by ID. */
  const granted = new Map<string, string[]>([["acme.weather", ["clipboard"]]]);
  const pending = new Map<string, StorePlan>();
  let nextToken = 1;
  const targetListeners = new Set<(target: StoreTarget) => void>();
  let target: StoreTarget | null = null;

  const listing = (plugin: MockPlugin): StoreListing => {
    const copy = installed.find((candidate) => candidate.id === plugin.id);
    const here = copy?.marketplace === plugin.marketplace;
    return {
      marketplace: plugin.marketplace,
      marketplaceTitle:
        marketplaces.find((candidate) => candidate.name === plugin.marketplace)?.title ?? "",
      id: plugin.id,
      name: plugin.name,
      version: plugin.version,
      description: plugin.description,
      author: plugin.author,
      categories: plugin.categories,
      icon: { type: "glyph", name: "blocks" },
      installed: copy?.version ?? null,
      installedHere: here,
      update: here && copy?.version !== plugin.version,
      revoked: plugin.revoked ?? null,
      incompatible: null,
      featured: plugin.featured,
      warning: plugin.capabilities.some((entry) => entry.warning),
    };
  };
  const find = (marketplace: string, id: string) => {
    const plugin = plugins.find(
      (candidate) => candidate.marketplace === marketplace && candidate.id === id,
    );
    if (!plugin) throw { kind: "notFound", message: `${marketplace} lists no ${id}` };
    return plugin;
  };
  const trust = (marketplace: string) =>
    marketplace === "spellbar"
      ? { kind: "official" as const, title: "Spellbar" }
      : {
          kind: "marketplace" as const,
          title: marketplaces.find((candidate) => candidate.name === marketplace)?.title ?? null,
        };
  const plan = (plugin: MockPlugin): StorePlan => {
    const copy = installed.find((candidate) => candidate.id === plugin.id);
    const allowed = granted.get(plugin.id) ?? [];
    const token = String(nextToken++);
    const result: StorePlan = {
      token,
      id: plugin.id,
      name: plugin.name,
      version: plugin.version,
      author: plugin.author,
      installedVersion: copy?.version ?? null,
      marketplace: plugin.marketplace,
      trust: trust(plugin.marketplace),
      source: `${plugin.marketplace === "spellbar" ? "Spellbar" : "Team Tools"} marketplace`,
      commit: plugin.marketplace === "team" ? "9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b" : null,
      sha256:
        plugin.marketplace === "spellbar"
          ? "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
          : null,
      attested: plugin.marketplace === "spellbar",
      capabilities: plugin.capabilities,
      added: copy ? plugin.capabilities.filter((entry) => !allowed.includes(entry.key)) : [],
      removed: [],
      replaces: null,
    };
    pending.set(token, result);
    return result;
  };

  return {
    async storeCatalogue(): Promise<StoreCatalogue> {
      const categories = [...new Set(plugins.flatMap((plugin) => plugin.categories))];
      return {
        marketplaces: structuredClone(marketplaces),
        listings: plugins.map(listing),
        categories,
        themes: [],
      };
    },
    async storeDetail(marketplace: string, id: string): Promise<StoreDetail> {
      const plugin = find(marketplace, id);
      return {
        listing: listing(plugin),
        trust: trust(marketplace),
        readme: plugin.readme,
        screenshots: [],
        capabilities: plugin.capabilities,
        commands: [
          { name: "search", title: `Search ${plugin.name}`, mode: "view", description: null },
        ],
        source:
          marketplace === "spellbar"
            ? `packages/${id}-${plugin.version}.spellbar`
            : "https://git.example.com/platform/spellbar-plugins.git",
        license: "MIT",
        updated: "2026-12-01",
      };
    },
    async addMarketplace(source: string): Promise<StoreMarketplace> {
      if (!source.trim()) throw { kind: "invalidArgument", message: "Enter a git URL or folder" };
      const name =
        source
          .split("/")
          .pop()
          ?.replace(/\.git$/, "") || "added";
      if (marketplaces.some((candidate) => candidate.name === name))
        throw { kind: "failed", message: `A marketplace named ${name} is added already` };
      const added: StoreMarketplace = {
        name,
        title: name,
        description: "",
        owner: "",
        source,
        official: false,
        plugins: 0,
        commit: "0123456789ab",
        fetchedAt: MOCK_NOW,
        problems: [],
        autoUpdate: false,
      };
      marketplaces.push(added);
      return structuredClone(added);
    },
    async removeMarketplace(name: string, uninstall: boolean) {
      const index = marketplaces.findIndex((candidate) => candidate.name === name);
      if (index < 0 || marketplaces[index]?.official)
        throw { kind: "failed", message: `${name} cannot be removed` };
      marketplaces.splice(index, 1);
      for (let i = plugins.length - 1; i >= 0; i--)
        if (plugins[i]?.marketplace === name) plugins.splice(i, 1);
      for (let i = installed.length - 1; i >= 0; i--) {
        const copy = installed[i];
        if (copy?.marketplace !== name) continue;
        if (uninstall) installed.splice(i, 1);
        else copy.marketplace = null;
      }
    },
    async refreshMarketplace(): Promise<StoreMarketplace[]> {
      for (const marketplace of marketplaces) marketplace.fetchedAt = MOCK_NOW;
      return structuredClone(marketplaces);
    },
    async setMarketplaceAutoUpdate(name: string, on: boolean) {
      const marketplace = marketplaces.find((candidate) => candidate.name === name);
      if (marketplace) marketplace.autoUpdate = on;
    },
    async prepareInstall(marketplace: string, id: string): Promise<StorePlan> {
      return plan(find(marketplace, id));
    },
    async prepareDirectInstall(source: string): Promise<StorePlan> {
      if (!source.trim()) throw { kind: "invalidArgument", message: "Enter a source" };
      const result = plan({
        marketplace: "",
        id: "me.notes",
        name: "Notes",
        version: "0.1.0",
        description: "",
        author: "Me",
        categories: [],
        featured: false,
        capabilities: [capability("fs.read", "Read files in ~/Notes")],
        readme: "",
      });
      result.marketplace = null;
      result.trust = { kind: "direct", title: null };
      result.source = source;
      return result;
    },
    async prepareUpdate(id: string): Promise<StorePlan> {
      const copy = installed.find((candidate) => candidate.id === id);
      if (!copy?.marketplace) throw { kind: "failed", message: `${id} has no update` };
      return plan(find(copy.marketplace, id));
    },
    async cancelInstall(token: string) {
      pending.delete(token);
    },
    async install(token: string): Promise<StorePlan> {
      const result = pending.get(token);
      if (!result) throw { kind: "failed", message: "This install expired; start it again" };
      pending.delete(token);
      const index = installed.findIndex((candidate) => candidate.id === result.id);
      if (index >= 0) installed.splice(index, 1);
      installed.push({
        id: result.id,
        version: result.version,
        marketplace: result.marketplace,
        source: result.source,
        pinned: result.sha256 ? `sha256 ${result.sha256.slice(0, 12)}` : "",
        update: null,
        revoked: null,
        missing: false,
      });
      granted.set(
        result.id,
        result.capabilities.map((entry) => entry.key),
      );
      return result;
    },
    async uninstall(id: string) {
      const index = installed.findIndex((candidate) => candidate.id === id);
      if (index < 0) throw { kind: "failed", message: `${id} is not installed` };
      installed.splice(index, 1);
      granted.delete(id);
    },
    async installedPlugins(): Promise<InstalledPlugin[]> {
      return structuredClone(installed);
    },
    async takeStoreTarget(): Promise<StoreTarget | null> {
      const taken = target;
      target = null;
      return taken;
    },
    onStoreTarget(listener: (target: StoreTarget) => void) {
      targetListeners.add(listener);
      return () => {
        targetListeners.delete(listener);
      };
    },
    onStoreChanged(_listener: () => void) {
      return () => {};
    },
    /** Simulates a store link while the window is open (or before it opens). */
    openStoreTarget(next: StoreTarget) {
      target = next;
      for (const listener of targetListeners) listener(next);
    },
  };
}
