import type {
  AiCommandFields,
  AiCommandRow,
  AiModel,
  AiState,
  LocalServerFields,
  McpServerConfig,
  McpState,
  ModelProgress,
  Preset,
  PresetFields,
  PresetsState,
  ProviderFields,
  ProvidersState,
  ToolInfo,
  ToolPolicy,
} from "../settings/types";

const GB = 1024 ** 3;

function mockModels(): AiModel[] {
  const common = {
    license: "Apache-2.0",
    licenseUrl:
      "https://github.com/DavidNiessen/spellbar/releases/download/models-2026.12/LICENSE-Qwen3.5.txt",
    quantization: "Q4_K_M",
    contextLength: 262144,
    onDisk: 0,
    status: { state: "notInstalled" },
    progress: null,
    error: null,
    inUse: false,
  } as const;
  return [
    {
      ...common,
      id: "chat-small",
      title: "Chat (Small)",
      family: "Qwen3.5 2B",
      description: "Writing, summaries and questions; the best choice for most computers.",
      minRamGb: 8,
      capabilities: ["chat", "tools"],
      size: 1.28 * GB,
    },
    {
      ...common,
      id: "chat-mini",
      title: "Chat (Mini)",
      family: "Qwen3.5 0.8B",
      description: "Quick rewrites on computers with little memory.",
      minRamGb: 4,
      capabilities: ["chat"],
      size: 0.53 * GB,
    },
  ];
}

function mockTools(): ToolInfo[] {
  const spellbar = (
    key: string,
    name: string,
    title: string,
    description: string,
    policy: ToolPolicy,
    capabilities: string[],
  ): ToolInfo => ({
    key: `spellbar:${key}`,
    name,
    title,
    description,
    source: { kind: "spellbar" },
    policy,
    defaultPolicy: policy,
    capabilities,
  });
  return [
    spellbar(
      "current-time",
      "current_time",
      "Current Date and Time",
      "The current local date, time, weekday and time zone.",
      "allow",
      [],
    ),
    spellbar(
      "search-files",
      "search_files",
      "Search Files",
      "Finds files and folders on this computer by name.",
      "allow",
      ["Search the file index"],
    ),
    spellbar(
      "clipboard-history",
      "read_clipboard_history",
      "Read Clipboard History",
      "Reads the text of the most recently copied items, newest first.",
      "ask",
      ["Read clipboard history"],
    ),
    spellbar(
      "start-timer",
      "start_timer",
      "Start Timer",
      "Starts a timer: a duration and an optional label, or an end time.",
      "ask-once",
      ["Start timers"],
    ),
    {
      key: "plugin:acme.issues/create-issue",
      name: "issues_create_issue",
      title: "Create Issue",
      description: "Files an issue in the team's tracker.",
      source: { kind: "plugin", id: "acme.issues", name: "Issues" },
      policy: "ask",
      defaultPolicy: "ask",
      capabilities: ["Connect to api.example.com"],
    },
  ];
}

export interface MockAiOptions {
  /** Models installed from the start, by ID. */
  installed?: string[];
  /** The user's AI commands. */
  commands?: AiCommandRow[];
  /** Milliseconds between progress steps of a download; 0 finishes at once. */
  stepMs?: number;
  /** Downloads fail at once with this reason. */
  downloadError?: string;
  /** MCP servers and the local server. */
  mcp?: McpState;
  /** External providers. */
  providers?: ProvidersState;
  /** Presets. */
  presets?: PresetsState;
}

function mockPresets(): PresetsState {
  return {
    presets: [
      {
        preset: {
          id: "reviewer",
          name: "Code Reviewer",
          instructions: "Review the code for bugs first, then style. Be brief.",
          temperature: 0.2,
          tools: ["spellbar:search-files"],
        },
        problems: [],
      },
    ],
    path: "/home/ada/.config/spellbar/ai-presets.json",
    error: null,
  };
}

const SHARED_PRESET_KIND = "spellbar-ai-preset";

const PROVIDER_KINDS: ProvidersState["kinds"] = [
  { kind: "openai", title: "OpenAI-compatible", baseUrl: "https://api.openai.com/v1" },
  { kind: "anthropic", title: "Anthropic-compatible", baseUrl: "https://api.anthropic.com" },
  { kind: "ollama", title: "Ollama", baseUrl: "http://localhost:11434/v1" },
  { kind: "lmStudio", title: "LM Studio", baseUrl: "http://localhost:1234/v1" },
];

function isLocalUrl(url: string): boolean {
  try {
    const host = new URL(url).hostname.replace(/^\[|\]$/g, "");
    return (
      host === "localhost" || host.endsWith(".localhost") || host === "::1" || /^127\./.test(host)
    );
  } catch {
    return false;
  }
}

function mockProviders(): ProvidersState {
  return {
    providers: [
      {
        provider: {
          id: "ollama",
          name: "Ollama",
          kind: "ollama",
          baseUrl: "http://localhost:11434/v1",
          model: "llama3.2",
        },
        hasKey: false,
        leavesDevice: false,
        problem: null,
      },
    ],
    features: ["chat", "quick-ai", "commands", "translate", "extensions"].map((feature) => ({
      feature,
      provider: null,
    })),
    kinds: PROVIDER_KINDS,
    error: null,
    keysInFile: false,
  };
}

function mockMcp(): McpState {
  return {
    servers: [
      {
        config: {
          name: "notes",
          enabled: true,
          transport: {
            kind: "stdio",
            command: "/usr/local/bin/notes-mcp",
            args: ["--vault", "~/Notes"],
            env: {},
          },
        },
        state: "ready",
        error: null,
        version: "2025-11-25",
        tools: ["search_notes", "create_note"],
      },
      {
        config: {
          name: "tickets",
          enabled: true,
          transport: { kind: "http", url: "https://mcp.example.com/mcp", headers: {} },
        },
        state: "failed",
        error: "The server refused the request (401)",
        version: null,
        tools: [],
      },
    ],
    local: {
      enabled: false,
      port: 47731,
      url: null,
      error: null,
      tokenPath: "/home/ada/.config/spellbar/mcp-token",
      exposed: ["spellbar:current-time", "spellbar:search-files"],
      clients: [{ name: "code-agent", approved: false, lastSeen: null }],
      tools: [
        { key: "spellbar:current-time", title: "Current Date and Time" },
        { key: "spellbar:search-files", title: "Search Files" },
        { key: "spellbar:clipboard-history", title: "Read Clipboard History" },
        { key: "spellbar:start-timer", title: "Start Timer" },
      ],
    },
  };
}

/** The AI part of the mock settings backend: two models, downloads that progress in steps. */
export function createMockAi(options: MockAiOptions = {}) {
  const models = mockModels();
  for (const model of models) {
    if (options.installed?.includes(model.id)) {
      model.status = { state: "installed" };
      model.onDisk = model.size ?? 0;
    }
  }
  const commands: AiCommandRow[] = structuredClone(options.commands ?? []);
  const tools = mockTools();
  const mcp: McpState = structuredClone(options.mcp ?? mockMcp());
  const mcpState = async () => structuredClone(mcp);
  const providers: ProvidersState = structuredClone(options.providers ?? mockProviders());
  const providersState = async () => structuredClone(providers);
  const presets: PresetsState = structuredClone(options.presets ?? mockPresets());
  const presetsState = async () => structuredClone(presets);
  let clipboard = "";
  const presetId = (name: string) => {
    const base =
      name
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "") || "preset";
    let id = base;
    for (let n = 2; presets.presets.some((row) => row.preset.id === id); n++) id = `${base}-${n}`;
    return id;
  };
  const checkPreset = (fields: PresetFields) => {
    if (!fields.name.trim()) throw { kind: "invalidArgument", message: "Give the preset a name." };
    const temperature = fields.temperature ?? null;
    if (temperature !== null && (temperature < 0 || temperature > 2))
      throw { kind: "invalidArgument", message: "The temperature is between 0 and 2." };
  };
  const mcpServer = (name: string) => {
    const server = mcp.servers.find((candidate) => candidate.config.name === name);
    if (!server) throw { kind: "notFound", message: `No server ${name}` };
    return server;
  };
  const stepMs = options.stepMs ?? 0;
  const timers = new Map<string, ReturnType<typeof setInterval>>();
  const changeListeners = new Set<() => void>();
  const progressListeners = new Set<(id: string, progress: ModelProgress) => void>();
  let running = false;
  let chats = 3;
  let nextCommand = 1;

  const changed = () => {
    const current = models.find((model) => model.status.state === "installed");
    for (const model of models) model.inUse = model === current;
    for (const listener of changeListeners) listener();
  };
  const find = (id: string) => {
    const model = models.find((candidate) => candidate.id === id);
    if (!model) throw { kind: "failed", message: `No model ${id} in the manifest` };
    return model;
  };
  const check = (fields: AiCommandFields) => {
    if (!fields.name.trim()) throw { kind: "invalidArgument", message: "Enter a name" };
    if (!fields.prompt.trim()) throw { kind: "invalidArgument", message: "Enter a prompt" };
  };
  const state = (): AiState => ({
    models: structuredClone(models),
    recommended: "chat-small",
    memoryGb: 16,
    freeSpace: 120 * GB,
    modelsDir: "/home/ada/.local/share/spellbar/models",
    release: "models-2026.12",
    customManifest: false,
    running,
    backends: running ? ["CPU"] : [],
    commands: structuredClone(commands),
    problems: [],
    commandsPath: "/home/ada/.config/spellbar/ai-commands.toml",
    chats,
    tools: structuredClone(tools),
    languages: ["English", "French", "German", "Japanese", "Spanish"],
    systemLanguage: "English",
    routes: providers.features.map((choice) => {
      const row = providers.providers.find((entry) => entry.provider.id === choice.provider);
      return {
        feature: choice.feature,
        provider: row?.provider.name ?? null,
        leavesDevice: row?.leavesDevice ?? false,
      };
    }),
  });

  return {
    aiState: async () => state(),
    downloadModel: async (id: string) => {
      const model = find(id);
      const total = model.size ?? 0;
      let downloaded = 0;
      if (options.downloadError) {
        model.progress = null;
        model.error = options.downloadError;
        changed();
        return;
      }
      model.progress = { downloaded, total, verifying: false };
      model.error = null;
      const finish = () => {
        clearInterval(timers.get(id));
        timers.delete(id);
        model.progress = null;
        model.status = { state: "installed" };
        model.onDisk = total;
        changed();
      };
      changed();
      if (stepMs === 0) {
        finish();
        return;
      }
      timers.set(
        id,
        setInterval(() => {
          downloaded = Math.min(total, downloaded + total / 8);
          model.progress = { downloaded, total, verifying: downloaded >= total };
          model.status = { state: "partial", downloaded };
          for (const listener of progressListeners) listener(id, model.progress);
          if (downloaded >= total) finish();
        }, stepMs),
      );
    },
    cancelModelDownload: async (id: string) => {
      const model = find(id);
      clearInterval(timers.get(id));
      timers.delete(id);
      model.progress = null;
      changed();
    },
    deleteModel: async (id: string) => {
      const model = find(id);
      model.status = { state: "notInstalled" };
      model.onDisk = 0;
      changed();
    },
    refreshModels: async () => state(),
    unloadModel: async () => {
      running = false;
      changed();
    },
    addAiCommand: async (fields: AiCommandFields) => {
      check(fields);
      const row = { id: `command-${nextCommand++}`, fields: structuredClone(fields) };
      commands.push(row);
      changed();
      return row;
    },
    updateAiCommand: async (id: string, fields: AiCommandFields) => {
      check(fields);
      const row = commands.find((candidate) => candidate.id === id);
      if (!row) throw { kind: "notFound", message: `No AI command ${id}` };
      row.fields = structuredClone(fields);
      changed();
      return row;
    },
    removeAiCommand: async (id: string) => {
      const at = commands.findIndex((candidate) => candidate.id === id);
      if (at !== -1) commands.splice(at, 1);
      changed();
    },
    setToolPolicy: async (key: string, policy: ToolPolicy | null) => {
      const tool = tools.find((candidate) => candidate.key === key);
      if (!tool) throw { kind: "notFound", message: `No tool ${key}` };
      tool.policy = policy ?? tool.defaultPolicy;
      return structuredClone(tools);
    },
    mcpState,
    saveMcpServer: async (original: string | null, config: McpServerConfig) => {
      if (!/^[A-Za-z0-9_-]{1,40}$/.test(config.name)) {
        throw {
          kind: "invalidArgument",
          message: "The name uses letters, digits, “-” and “_”, at most 40 of them",
        };
      }
      const existing = original === null ? undefined : mcpServer(original);
      if (existing) existing.config = structuredClone(config);
      else
        mcp.servers.push({
          config: structuredClone(config),
          state: "ready",
          error: null,
          version: "2025-11-25",
          tools: ["echo"],
        });
      return mcpState();
    },
    removeMcpServer: async (name: string) => {
      mcp.servers = mcp.servers.filter((server) => server.config.name !== name);
      return mcpState();
    },
    setMcpServerEnabled: async (name: string, enabled: boolean) => {
      const server = mcpServer(name);
      server.config.enabled = enabled;
      server.state = enabled ? "ready" : "off";
      return mcpState();
    },
    reconnectMcpServer: async (name: string) => {
      mcpServer(name).state = "connecting";
      return mcpState();
    },
    setLocalMcpServer: async (fields: LocalServerFields) => {
      Object.assign(mcp.local, fields);
      mcp.local.url = fields.enabled ? `http://127.0.0.1:${fields.port}/mcp` : null;
      return mcpState();
    },
    setMcpClient: async (name: string, approved: boolean | null) => {
      if (approved === null) {
        mcp.local.clients = mcp.local.clients.filter((client) => client.name !== name);
      } else {
        for (const client of mcp.local.clients)
          if (client.name === name) client.approved = approved;
      }
      return mcpState();
    },
    copyMcpToken: async () => {},
    aiProviders: providersState,
    saveAiProvider: async (fields: ProviderFields, key: string | null) => {
      const url = fields.baseUrl.trim();
      if (!fields.name.trim())
        throw { kind: "invalidArgument", message: "Give the provider a name." };
      if (!fields.model.trim())
        throw { kind: "invalidArgument", message: "Name the model that answers." };
      if (url.startsWith("http://") && !isLocalUrl(url))
        throw {
          kind: "invalidArgument",
          message: "A provider on another computer needs an https:// URL.",
        };
      let id = fields.id ?? "";
      if (!id) {
        const base =
          fields.name
            .toLowerCase()
            .replace(/[^a-z0-9]+/g, "-")
            .replace(/^-|-$/g, "") || "provider";
        id = base;
        for (let n = 2; providers.providers.some((row) => row.provider.id === id); n++)
          id = `${base}-${n}`;
      }
      const provider = {
        id,
        name: fields.name.trim(),
        kind: fields.kind,
        baseUrl: url,
        model: fields.model.trim(),
      };
      const existing = providers.providers.find((row) => row.provider.id === id);
      const hasKey = key === null ? (existing?.hasKey ?? false) : key.trim() !== "";
      const row = { provider, hasKey, leavesDevice: !isLocalUrl(url), problem: null };
      if (existing) Object.assign(existing, row);
      else providers.providers.push(row);
      return providersState();
    },
    removeAiProvider: async (id: string) => {
      providers.providers = providers.providers.filter((row) => row.provider.id !== id);
      for (const choice of providers.features) if (choice.provider === id) choice.provider = null;
      changed();
      return providersState();
    },
    chooseAiProvider: async (feature: string, provider: string | null) => {
      const choice = providers.features.find((candidate) => candidate.feature === feature);
      if (!choice) throw { kind: "invalidArgument", message: `No feature ${feature}` };
      choice.provider = provider;
      changed();
      return providersState();
    },
    aiPresets: presetsState,
    saveAiPreset: async (fields: PresetFields) => {
      checkPreset(fields);
      const blank = (value: string | null | undefined) => (value?.trim() ? value.trim() : null);
      const id = fields.id ?? presetId(fields.name);
      const model = blank(fields.model);
      const provider = blank(fields.provider);
      const preset: Preset = {
        id,
        name: fields.name.trim(),
        instructions: fields.instructions.trim(),
        ...(model ? { model } : {}),
        ...(provider ? { provider } : {}),
        ...(fields.temperature != null ? { temperature: fields.temperature } : {}),
        ...(fields.tools ? { tools: fields.tools } : {}),
      };
      const existing = presets.presets.find((row) => row.preset.id === id);
      if (existing) existing.preset = preset;
      else presets.presets.push({ preset, problems: [] });
      return presetsState();
    },
    removeAiPreset: async (id: string) => {
      presets.presets = presets.presets.filter((row) => row.preset.id !== id);
      return presetsState();
    },
    shareAiPreset: async (id: string) => {
      const row = presets.presets.find((candidate) => candidate.preset.id === id);
      if (!row) throw { kind: "notFound", message: `No preset ${id}` };
      const { id: _id, ...rest } = row.preset;
      clipboard = JSON.stringify({ ...rest, kind: SHARED_PRESET_KIND }, null, 2);
      return clipboard;
    },
    importAiPreset: async (text: string | null) => {
      let shared: Record<string, unknown>;
      try {
        shared = JSON.parse(text ?? clipboard);
      } catch {
        throw { kind: "invalidArgument", message: "This is not a shared preset." };
      }
      if (shared.kind !== SHARED_PRESET_KIND || typeof shared.name !== "string")
        throw { kind: "invalidArgument", message: "This is not a shared preset." };
      const preset: Preset = {
        id: presetId(shared.name),
        name: shared.name,
        instructions: typeof shared.instructions === "string" ? shared.instructions : "",
        ...(typeof shared.temperature === "number" ? { temperature: shared.temperature } : {}),
        ...(Array.isArray(shared.tools) ? { tools: shared.tools as string[] } : {}),
      };
      presets.presets.push({ preset, problems: [] });
      return presetsState();
    },
    aiProviderModels: async (fields: ProviderFields) =>
      fields.kind === "ollama" ? ["llama3.2", "qwen3:8b"] : ["model-large", "model-small"],
    clearChats: async () => {
      chats = 0;
      changed();
    },
    openChat: async () => {},
    onAiChanged: (listener: () => void) => {
      changeListeners.add(listener);
      return () => {
        changeListeners.delete(listener);
      };
    },
    onModelProgress: (listener: (id: string, progress: ModelProgress) => void) => {
      progressListeners.add(listener);
      return () => {
        progressListeners.delete(listener);
      };
    },
  };
}
