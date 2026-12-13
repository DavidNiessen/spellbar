import type {
  AiCommandFields,
  AiCommandRow,
  AiModel,
  AiState,
  ModelProgress,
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
  });

  return {
    aiState: async () => state(),
    downloadModel: async (id: string) => {
      const model = find(id);
      const total = model.size ?? 0;
      let downloaded = 0;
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
