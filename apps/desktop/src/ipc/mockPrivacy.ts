import type {
  AiToolRow,
  AuditQuery,
  AuditRow,
  CapabilityDecision,
  DataStore,
  DataStoreKind,
  PluginPrivacyRow,
  PrivacyOverview,
} from "../settings/types";

/** "Now" of the mock, so times read the same in every screenshot and test. */
export const MOCK_NOW = Date.UTC(2026, 11, 12, 9, 30);

const MINUTE = 60_000;

/** The plugins of the mock dashboard: the issues example and one that was removed. */
function mockPlugins(): PluginPrivacyRow[] {
  return [
    {
      id: "spellbar.issues",
      name: "Issues",
      version: "0.1.0",
      icon: { type: "glyph", name: "blocks" },
      folder: "/home/ada/.local/share/spellbar/plugins/spellbar.issues",
      loaded: true,
      userDisabled: false,
      hostDisabled: null,
      capabilities: [
        {
          key: "network",
          declared: "Connect to jsonplaceholder.typicode.com",
          granted: "Connect to jsonplaceholder.typicode.com",
          warning: false,
          state: "allow",
          lastUsed: MOCK_NOW - 2 * MINUTE,
          lastAllowed: MOCK_NOW - 2 * MINUTE,
        },
        {
          key: "clipboard",
          declared: "Write to the clipboard",
          granted: null,
          warning: false,
          state: "ask",
          lastUsed: null,
          lastAllowed: null,
        },
      ],
      storageBytes: 1_843,
      cacheBytes: 48_210,
      scheduled: [
        {
          name: "count-open",
          title: "Count Open Issues",
          mode: "background",
          intervalSecs: 60,
          nextRunSecs: 41,
          lastRun: { time: MOCK_NOW - 19_000, durationMs: 312, error: null },
        },
        {
          name: "issues-menu",
          title: "Issues Menu",
          mode: "tray",
          intervalSecs: 300,
          nextRunSecs: 230,
          lastRun: {
            time: MOCK_NOW - 70_000,
            durationMs: 15_004,
            error: "jsonplaceholder.typicode.com did not answer in time",
          },
        },
      ],
    },
    {
      id: "acme.weather",
      name: "acme.weather",
      version: null,
      icon: { type: "glyph", name: "blocks" },
      folder: null,
      loaded: false,
      userDisabled: false,
      hostDisabled: null,
      capabilities: [
        {
          key: "network",
          declared: null,
          granted: "Connect to api.weather.example",
          warning: false,
          state: "allow",
          lastUsed: MOCK_NOW - 3 * 24 * 60 * MINUTE,
          lastAllowed: MOCK_NOW - 3 * 24 * 60 * MINUTE,
        },
      ],
      storageBytes: 0,
      cacheBytes: 0,
      scheduled: [],
    },
  ];
}

/** The audit log of the mock, newest first: a web request every few minutes, and some denials. */
function mockAudit(): AuditRow[] {
  const rows: AuditRow[] = [];
  for (let index = 0; index < 120; index++) {
    const time = MOCK_NOW - 2 * MINUTE - index * 3 * MINUTE;
    if (index % 9 === 4) {
      rows.push({
        time,
        plugin: "spellbar.issues",
        capability: "clipboard",
        detail: "write",
        allowed: false,
        reason: "The user has not allowed it yet",
        method: null,
        status: null,
        bytes: null,
        error: null,
        count: 1,
        lastTime: null,
      });
      continue;
    }
    const failed = index % 13 === 7;
    rows.push({
      time,
      plugin: "spellbar.issues",
      capability: "network",
      detail: "jsonplaceholder.typicode.com",
      allowed: true,
      reason: null,
      method: index % 5 === 3 ? "POST" : "GET",
      status: failed ? null : index % 5 === 3 ? 201 : 200,
      bytes: failed ? null : 1_024 + ((index * 733) % 27_000),
      error: failed ? "jsonplaceholder.typicode.com did not answer in time" : null,
      count: 1,
      lastTime: null,
    });
  }
  // A widget that polls every few seconds: its reads are coalesced into one entry an hour.
  rows.push({
    time: MOCK_NOW - 52 * MINUTE,
    plugin: "spellbar.system-monitor",
    capability: "system.stats",
    detail: "cpu",
    allowed: true,
    reason: null,
    method: null,
    status: null,
    bytes: null,
    error: null,
    count: 1_040,
    lastTime: MOCK_NOW - 2 * MINUTE,
  });
  rows.push({
    time: MOCK_NOW - 3 * 24 * 60 * MINUTE,
    plugin: "acme.weather",
    capability: "network",
    detail: "api.weather.example",
    allowed: true,
    reason: null,
    method: "GET",
    status: 200,
    bytes: 3_311,
    error: null,
    count: 1,
    lastTime: null,
  });
  // Newest first, by when each entry began, as the log keeps them.
  return rows.sort((a, b) => (b.time ?? 0) - (a.time ?? 0));
}

function mockStores(): DataStore[] {
  return [
    { kind: "clipboard", available: true, entries: 42, bytes: 1_310_720 },
    { kind: "fileIndex", available: true, entries: 184_220, bytes: 9_437_184 },
    { kind: "contentIndex", available: true, entries: 12_874, bytes: 48_234_496 },
    { kind: "ranking", available: true, entries: 318, bytes: 21_504 },
    { kind: "searchHistory", available: true, entries: 57, bytes: 1_380 },
    { kind: "arguments", available: true, entries: 9, bytes: 412 },
  ];
}

function accepts(query: AuditQuery, row: AuditRow): boolean {
  return (
    (!query.plugin || row.plugin === query.plugin) &&
    (!query.capability || row.capability === query.capability) &&
    (query.since == null || Math.max(row.time ?? 0, row.lastTime ?? 0) >= query.since) &&
    (query.before == null || (row.time ?? 0) < query.before)
  );
}

/** The privacy dashboard of the mock settings backend. */
export function createMockPrivacy(setDisabled: (ids: string[]) => void) {
  const plugins = mockPlugins();
  let audit = mockAudit();
  const stores = mockStores();
  const aiTools: AiToolRow[] = [
    {
      key: "spellbar:search-files",
      title: "Search Files",
      source: "Spellbar",
      policy: "allow",
      capabilities: ["Search the file index"],
      lastUsed: MOCK_NOW - 5 * 60_000,
    },
    {
      key: "spellbar:clipboard-history",
      title: "Read Clipboard History",
      source: "Spellbar",
      policy: "ask",
      capabilities: ["Read clipboard history"],
      lastUsed: null,
    },
  ];
  const plugin = (id: string) => {
    const found = plugins.find((candidate) => candidate.id === id);
    if (!found) throw { kind: "notFound", message: `${id} is not known` };
    return found;
  };
  return {
    overview(): PrivacyOverview {
      return {
        pluginsAvailable: true,
        plugins: structuredClone(plugins),
        auditBytes: audit.length * 180,
        stores: structuredClone(stores),
        aiTools: structuredClone(aiTools),
        aiProviders: [
          {
            name: "Ollama",
            baseUrl: "http://localhost:11434/v1",
            leavesDevice: false,
            features: ["chat"],
            lastUsed: Date.now() - 5 * 60_000,
          },
        ],
      };
    },
    audit(query: AuditQuery, limit: number): AuditRow[] {
      return structuredClone(audit.filter((row) => accepts(query, row)).slice(0, limit));
    },
    exportCount(query: AuditQuery): number {
      return audit.filter((row) => accepts(query, row)).length;
    },
    clearData(id: string) {
      const found = plugin(id);
      found.storageBytes = 0;
      found.cacheBytes = 0;
    },
    forget(id: string) {
      const found = plugin(id);
      if (found.loaded) throw { kind: "failed", message: `${id} is still loaded` };
      plugins.splice(plugins.indexOf(found), 1);
      audit = audit.filter((row) => row.plugin !== id);
    },
    /** Follows a tool's policy changed in the AI mock. */
    setToolPolicy(key: string, policy: AiToolRow["policy"]) {
      const tool = aiTools.find((candidate) => candidate.key === key);
      if (tool) tool.policy = policy;
    },
    setEnabled(id: string, enabled: boolean) {
      plugin(id).userDisabled = !enabled;
      setDisabled(plugins.filter((found) => found.userDisabled).map((found) => found.id));
    },
    setCapability(id: string, key: string, decision: CapabilityDecision) {
      const capability = plugins
        .find((candidate) => candidate.id === id)
        ?.capabilities.find((candidate) => candidate.key === key);
      if (!capability) return;
      capability.state = decision;
      capability.granted = decision === "allow" ? capability.declared : null;
    },
    clearStore(kind: DataStoreKind) {
      const store = stores.find((candidate) => candidate.kind === kind);
      if (!store) return;
      // The file index is read again rather than left empty.
      if (kind !== "fileIndex") {
        store.entries = 0;
        store.bytes = 0;
      }
    },
  };
}
