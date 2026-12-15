import type { SettingsBackend } from "../settings/backend";
import type {
  BackupInfo,
  ConflictDecision,
  FileChange,
  ItemKey,
  LocalItem,
  LocalSettings,
  PackInfo,
  PackPreview,
  SyncConflict,
  SyncOutcome,
  SyncRule,
  SyncState,
} from "../settings/types";
import { MOCK_NOW } from "./mockPrivacy";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** The sync rules, as the main process lists them. */
const RULES: SyncRule[] = [
  { pattern: "settings.toml", class: "synced", what: "Settings" },
  { pattern: "commands.toml", class: "synced", what: "Aliases, hotkeys and turned-off commands" },
  { pattern: "snippets.toml", class: "synced", what: "Snippets" },
  { pattern: "quicklinks.toml", class: "synced", what: "Quicklinks" },
  { pattern: "scripts/", class: "synced", what: "Script commands" },
  { pattern: "ai-commands.toml", class: "synced", what: "AI commands" },
  { pattern: "workflows/", class: "synced", what: "Workflows" },
  { pattern: "window-layouts.toml", class: "synced", what: "Window commands and layouts" },
  { pattern: "themes/", class: "synced", what: "Your themes" },
  { pattern: "packs.toml", class: "synced", what: "Installed packs" },
  { pattern: "plugins.lock", class: "local", what: "Installed plugins of this computer" },
  { pattern: "mcp-token", class: "secret", what: "The token of Spellbar's MCP server" },
];

const SETTINGS_CHANGE: FileChange = {
  path: "settings.toml",
  kind: "modified",
  added: 2,
  removed: 1,
  preview:
    '@@ -3,4 +3,5 @@\n [appearance]\n-themeId = "spellbar.default"\n+themeId = "nord"\n+fontSize = 14\n [bar]',
};

const SNIPPETS_CHANGE: FileChange = {
  path: "snippets.toml",
  kind: "added",
  added: 6,
  removed: 0,
  preview:
    '@@ -0,0 +1,6 @@\n+[[snippets]]\n+id = "sig"\n+name = "Signature"\n+keyword = ";sig"\n+text = "Best, Ada"\n+',
};

function backups(): BackupInfo[] {
  return [
    {
      id: "2026-12-12_09-00-00-scheduled",
      createdMs: MOCK_NOW - 30 * 60_000,
      reason: "scheduled",
      machine: "ada-laptop",
      files: 9,
      size: 18_432,
    },
    {
      id: "2026-12-11_17-42-10-before-sync",
      createdMs: MOCK_NOW - 16 * HOUR,
      reason: "before-sync",
      machine: "ada-laptop",
      files: 9,
      size: 18_120,
    },
    {
      id: "2026-12-08_10-15-00-manual",
      createdMs: MOCK_NOW - 4 * DAY,
      reason: "manual",
      machine: "ada-laptop",
      files: 8,
      size: 16_004,
    },
  ];
}

function packs(): PackInfo[] {
  return [
    {
      name: "team-tools",
      title: "Team Tools",
      source: "github.com/acme/spellbar-team",
      reference: null,
      commit: "4f2a9c1",
      updatedMs: MOCK_NOW - 3 * DAY,
      autoUpdate: false,
      items: 7,
      updateAvailable: true,
      problem: null,
    },
  ];
}

const CONFLICT: SyncConflict = {
  path: "quicklinks.toml",
  kind: "both-changed",
  ours: '[[quicklinks]]\nid = "issues"\nurl = "https://example.com/issues?q={query}"\n',
  theirs: '[[quicklinks]]\nid = "issues"\nurl = "https://example.com/issues/search?q={query}"\n',
  marked:
    '[[quicklinks]]\nid = "issues"\n<<<<<<< this computer\nurl = "https://example.com/issues?q={query}"\n=======\nurl = "https://example.com/issues/search?q={query}"\n>>>>>>> other computer\n',
  binary: false,
};

/** Sync, backups and packs for the mock settings backend. */
export function createMockSync(wait: () => Promise<void>): Pick<
  SettingsBackend,
  | "syncState"
  | "saveSyncSettings"
  | "previewMove"
  | "moveConfigFolder"
  | "connectGit"
  | "syncNow"
  | "setGitToken"
  | "resolveConflictCopy"
  | "pickSettingsExport"
  | "pickSettingsImport"
  | "exportSettings"
  | "previewImport"
  | "importSettings"
  | "backupNow"
  | "previewBackup"
  | "restoreBackup"
  | "deleteBackup"
  | "revealBackups"
  | "previewPack"
  | "previewPackUpdate"
  | "installPack"
  | "packRemoval"
  | "removePack"
  | "setPackAutoUpdate"
  | "checkPacks"
  | "packItems"
  | "exportPack"
  | "onSyncChanged"
> & {
  /** Makes the next sync find a conflict, as when two computers changed the same line. */
  conflictNext(): void;
} {
  const listeners = new Set<() => void>();
  const changed = () => {
    for (const listener of listeners) listener();
  };
  let settings: LocalSettings = {
    configFolder: null,
    git: { autoSync: true, intervalMinutes: 15, username: null },
    backups: { enabled: true, intervalHours: 24, keepLast: 10, days: 14, weeks: 8 },
  };
  let list = backups();
  let installed = packs();
  let remote: string | null = null;
  let hasToken = false;
  let conflicts: SyncConflict[] = [];
  let conflictNext = false;
  let lastSyncMs: number | null = null;
  let lastSummary: string | null = null;
  let copies = [
    {
      copy: "snippets (conflicted copy 2026-12-10).toml",
      original: "snippets.toml",
      change: SNIPPETS_CHANGE,
    },
  ];
  let plans = 0;

  const outcome = (): SyncOutcome => {
    if (conflictNext) {
      conflictNext = false;
      conflicts = [CONFLICT];
      return { kind: "conflicts", conflicts };
    }
    conflicts = [];
    lastSyncMs = MOCK_NOW;
    lastSummary = "Up to date";
    return { kind: "upToDate" };
  };

  const preview = (update: boolean): PackPreview => ({
    token: ++plans,
    manifest: {
      name: "team-tools",
      title: "Team Tools",
      description: "Links, snippets and workflows the team shares.",
      author: "Acme",
      version: "1.2.0",
    },
    source: "github.com/acme/spellbar-team",
    commit: "9b1e07d",
    update,
    items: [
      {
        key: { kind: "quicklink", id: "issues" },
        name: "Issues",
        action: update ? "unchanged" : "add",
        conflict: null,
        change: null,
      },
      {
        key: { kind: "snippet", id: "sig" },
        name: "Signature",
        action: update ? "update" : "add",
        conflict: { kind: "exists" },
        change: SNIPPETS_CHANGE,
      },
      {
        key: { kind: "workflow", id: "standup" },
        name: "Stand-up Notes",
        action: "add",
        conflict: null,
        change: null,
      },
    ],
    problems: [],
  });

  return {
    async syncState(): Promise<SyncState> {
      await wait();
      return {
        configDir: settings.configFolder ?? "/home/ada/.config/spellbar",
        defaultConfigDir: "/home/ada/.config/spellbar",
        configSource: settings.configFolder ? "chosen" : "default",
        dataDir: "/home/ada/.local/share/spellbar",
        backupsDir: "/home/ada/.local/share/spellbar/backups",
        machine: "ada-laptop",
        machineKey: "ada-laptop",
        tables: [
          "general",
          "appearance",
          "bar",
          "hyper-key",
          "clipboard",
          "files",
          "notes",
          "ai",
          "advanced",
        ],
        settings,
        rules: RULES,
        git: {
          repo: {
            initialized: remote !== null,
            remote,
            branch: "main",
            head: remote ? "a1b2c3d" : null,
            changes: remote ? [SETTINGS_CHANGE] : [],
          },
          hasToken,
          lastSyncMs,
          lastError: null,
          lastSummary,
          conflicts,
        },
        conflictCopies: copies,
        backups: list,
        packs: installed,
      };
    },
    async saveSyncSettings(next) {
      await wait();
      settings = { ...next, configFolder: settings.configFolder };
      changed();
    },
    async previewMove(folder) {
      await wait();
      return {
        target: folder,
        hasSettings: folder.includes("Sync"),
        isRepository: false,
        isDefault: folder === "/home/ada/.config/spellbar",
        replaced: folder.includes("Sync") ? [SETTINGS_CHANGE] : [],
        theirFiles: folder.includes("Sync") ? 6 : 0,
      };
    },
    async moveConfigFolder(folder) {
      await wait();
      settings = { ...settings, configFolder: folder };
      changed();
    },
    async connectGit(url, _branch, token) {
      await wait();
      remote = url;
      if (token) hasToken = true;
      return outcome();
    },
    async syncNow(decisions: ConflictDecision[] | null) {
      await wait();
      if (!remote) throw { kind: "invalidArgument", message: "Git sync is not set up" };
      if (decisions) {
        conflicts = [];
        lastSyncMs = MOCK_NOW;
        lastSummary = `Merged ${decisions.length} ${decisions.length === 1 ? "file" : "files"} and pushed`;
        changed();
        return { kind: "synced", pulled: decisions.map((decision) => decision.path), pushed: true };
      }
      const result = outcome();
      changed();
      return result;
    },
    async setGitToken(token) {
      await wait();
      hasToken = token !== null;
      changed();
    },
    async resolveConflictCopy(copy) {
      await wait();
      copies = copies.filter((entry) => entry.copy !== copy);
      changed();
    },
    async pickSettingsExport() {
      return "/home/ada/spellbar.spellbar-settings";
    },
    async pickSettingsImport() {
      return "/home/ada/Downloads/work.spellbar-settings";
    },
    async exportSettings() {
      await wait();
      return 9;
    },
    async previewImport() {
      await wait();
      return {
        machine: "ada-desktop",
        createdMs: MOCK_NOW - 2 * DAY,
        appVersion: "0.9.0",
        files: 8,
        changes: [SETTINGS_CHANGE, SNIPPETS_CHANGE],
      };
    },
    async importSettings(_path, paths) {
      await wait();
      changed();
      return paths ?? [SETTINGS_CHANGE.path, SNIPPETS_CHANGE.path];
    },
    async backupNow() {
      await wait();
      const backup: BackupInfo = {
        id: "2026-12-12_09-30-00-manual",
        createdMs: MOCK_NOW,
        reason: "manual",
        machine: "ada-laptop",
        files: 9,
        size: 18_500,
      };
      if (list.some((entry) => entry.id === backup.id)) return null;
      list = [backup, ...list];
      changed();
      return backup;
    },
    async previewBackup() {
      await wait();
      return [SETTINGS_CHANGE];
    },
    async restoreBackup(_id, paths) {
      await wait();
      changed();
      return paths ?? [SETTINGS_CHANGE.path];
    },
    async deleteBackup(id) {
      await wait();
      list = list.filter((entry) => entry.id !== id);
      changed();
    },
    async revealBackups() {},
    async previewPack() {
      await wait();
      return preview(false);
    },
    async previewPackUpdate() {
      await wait();
      return preview(true);
    },
    async installPack(_token, _replace: ItemKey[], autoUpdate) {
      await wait();
      const [original] = packs();
      const existing = installed.find((pack) => pack.name === "team-tools") ?? original;
      if (!existing) return;
      const pack: PackInfo = {
        ...existing,
        commit: "9b1e07d",
        updateAvailable: false,
        autoUpdate: autoUpdate ?? existing.autoUpdate,
        updatedMs: MOCK_NOW,
      };
      installed = [...installed.filter((entry) => entry.name !== pack.name), pack];
      changed();
    },
    async packRemoval() {
      await wait();
      return {
        removed: [
          { kind: "quicklink", id: "issues" },
          { kind: "workflow", id: "standup" },
        ],
        changed: [{ kind: "snippet", id: "sig" }],
        restored: [{ kind: "workflow", id: "standup" }],
      };
    },
    async removePack(name) {
      await wait();
      installed = installed.filter((pack) => pack.name !== name);
      changed();
    },
    async setPackAutoUpdate(name, on) {
      await wait();
      installed = installed.map((pack) =>
        pack.name === name ? { ...pack, autoUpdate: on } : pack,
      );
      changed();
    },
    async checkPacks() {
      await wait();
    },
    async packItems(): Promise<LocalItem[]> {
      await wait();
      return [
        { key: { kind: "quicklink", id: "issues" }, name: "Issues", pack: "Team Tools" },
        { key: { kind: "quicklink", id: "docs" }, name: "Docs", pack: null },
        { key: { kind: "snippet", id: "addr" }, name: "Address", pack: null },
        { key: { kind: "workflow", id: "standup" }, name: "Stand-up Notes", pack: "Team Tools" },
        { key: { kind: "theme", id: "nord" }, name: "Nord", pack: null },
      ];
    },
    async exportPack(request) {
      await wait();
      return {
        changed: ["spellbar-pack.json", ...request.items.map((item) => `${item.kind}/${item.id}`)],
        commit: "c0ffee1",
        published: request.publish,
      };
    },
    onSyncChanged(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    conflictNext() {
      conflictNext = true;
    },
  };
}
