import type { SettingsBackend } from "../settings/backend";
import type {
  AppChoice,
  CalendarChoice,
  CommandGroup,
  CommandRow,
  ExtensionSettings,
  FallbackRow,
  FileIndexStatus,
  FocusCategory,
  FocusPreset,
  HotkeyMode,
  HotkeySupport,
  HyperKeyStatus,
  Icon,
  LaunchPresetForm,
  LibrarySummary,
  Override,
  PimStatus,
  Problem,
  QuickKeyRow,
  SettingChange,
  Settings,
  SettingsState,
  StoreTarget,
  WindowCommandFields,
  WindowLayoutFields,
  WindowLayouts,
} from "../settings/types";
import { createMockAi, type MockAiOptions } from "./mockAi";
import { createMockLibrary } from "./mockLibrary";
import { createMockPrivacy } from "./mockPrivacy";
import { createMockStore } from "./mockStore";
import { createMockSync } from "./mockSync";
import { createMockThemes } from "./mockThemes";
import { createMockUpdates, type MockUpdatesOptions } from "./mockUpdates";
import { createMockWorkflows } from "./mockWorkflows";

/** Rejects like a command does: `{ kind, message }`. */
function invalid(message: string): never {
  throw { kind: "invalidArgument", message };
}

const glyph = (name: string): Icon => ({ type: "glyph", name });
const app = (appId: string): Icon => ({ type: "app", appId });

function row(id: string, title: string, icon: Icon, extra: Partial<CommandRow> = {}): CommandRow {
  return {
    id,
    title,
    subtitle: null,
    icon,
    ownAlias: null,
    alias: null,
    hotkey: null,
    hotkeyMode: "open",
    enabled: true,
    application: false,
    launch: null,
    ...extra,
  };
}

const plainPreset = (name: string | null = null): LaunchPresetForm => ({
  name,
  arguments: "",
  environment: "",
  workingDirectory: null,
  administrator: false,
});

function initialGroups(): CommandGroup[] {
  const application = (key: string, title: string, extra: Partial<CommandRow> = {}) =>
    row(`apps:${key}`, title, app(key), {
      application: true,
      launch: { default: plainPreset(), presets: [], canRunElevated: true },
      ...extra,
    });
  return [
    {
      id: "apps",
      title: "Applications",
      commands: [
        application("org.gnome.Calculator.desktop", "Calculator"),
        application("firefox.desktop", "Firefox", {
          alias: "ff",
          hotkey: "Ctrl+Alt+F",
          launch: {
            default: { ...plainPreset(), arguments: "--new-window" },
            presets: [
              {
                ...plainPreset("Work Profile"),
                arguments: "-P work",
                environment: "MOZ_ENABLE_WAYLAND=1",
              },
            ],
            canRunElevated: true,
          },
        }),
        application("org.keepassxc.KeePassXC.desktop", "KeePassXC"),
        application("org.gnome.Terminal.desktop", "Terminal", {
          hotkey: "Ctrl+Alt+T",
          hotkeyMode: "toggle",
        }),
        application("code.desktop", "Visual Studio Code", { ownAlias: "code" }),
      ],
    },
    {
      id: "spellbar",
      title: "Spellbar",
      commands: [
        row("spellbar:settings", "Open Settings", glyph("settings"), { subtitle: "Spellbar" }),
        row("spellbar:emoji", "Search Emoji & Symbols", glyph("smile")),
        row("web:search", "Search the Web", glyph("globe")),
      ],
    },
    {
      id: "system",
      title: "System",
      commands: [
        row("system:lock", "Lock Screen", glyph("lock")),
        row("system:sleep", "Sleep", glyph("moon"), { enabled: false }),
        row("system:restart", "Restart", glyph("rotate-ccw")),
      ],
    },
    {
      id: "window",
      title: "Window Management",
      commands: [
        row("window:left-half", "Left Half", glyph("panel-left"), { hotkey: "Ctrl+Alt+Left" }),
        row("window:right-half", "Right Half", glyph("panel-right")),
      ],
    },
    {
      id: "clipboard",
      title: "Clipboard",
      commands: [row("clipboard:history", "Clipboard History", glyph("clipboard"))],
    },
    {
      id: "quicklinks",
      title: "Quicklinks",
      commands: [
        row("quicklinks:github-search", "GitHub Search", glyph("globe"), { alias: "gh" }),
        row("quicklinks:docs", "Team Docs", glyph("globe")),
      ],
    },
    {
      id: "scripts",
      title: "Scripts",
      commands: [row("scripts:/home/ada/scripts/build.sh", "Build Project", glyph("terminal"))],
    },
    {
      id: "plugins",
      title: "Plugins",
      commands: [
        row("plugins:spellbar.issues/search-issues", "Search Issues", glyph("blocks"), {
          subtitle: "Issues",
          alias: "is",
        }),
        row("plugins:spellbar.issues/create-issue", "Create Issue", glyph("blocks"), {
          subtitle: "Issues",
        }),
      ],
    },
  ];
}

const DEFAULT_SETTINGS: Settings = {
  general: { launchAtLogin: false, showInTray: true, checkForUpdates: true },
  appearance: { theme: "system", themeId: "spellbar.default", reduceMotion: false },
  bar: {
    hotkey: "Alt+Space",
    popToRootAfter: 90,
    size: "default",
    compact: false,
    searchHistory: true,
    contextAwareness: true,
  },
  hyperKey: { enabled: false, key: "capsLock", quickPress: "escape" },
  fallbacks: { order: [], disabled: [] },
  clipboard: {
    history: true,
    keepDays: 30,
    maxItems: 1000,
    excludeApps: [],
    ignorePasswords: true,
    recognizeText: true,
  },
  files: {
    roots: [],
    includeHidden: false,
    contentsInRoot: false,
    contentIndex: true,
    systemContentSearch: true,
    contentKinds: ["text", "code", "pdf", "office", "images"],
    contentMaxMb: 25,
    contentExcluded: [],
    pauseOnBattery: true,
  },
  browsers: { bookmarksInRoot: true, historyInRoot: false },
  automations: { shortcutsInRoot: true },
  developer: { projectRoots: [], editor: "", terminal: "" },
  contacts: { enabled: true, folders: [] },
  calendar: { enabled: true, folders: [], hidden: [] },
  windowManagement: { gap: 8, menuItemsInRoot: false },
  notes: { folder: "", inRoot: true },
  focus: {
    defaultMinutes: 25,
    preset: "deep-work",
    blockedApps: "minimize",
    doNotDisturb: true,
    focusBar: true,
  },
  ai: {
    downloadModel: false,
    model: "",
    contextLength: 8192,
    threads: 0,
    gpu: true,
    idleMinutes: 5,
    memoryLimitGb: 0,
    keepChats: true,
    translateTo: "",
  },
  plugins: { devFolders: [], disabled: [] },
  advanced: { logLevel: "info" },
};

const KEYS: Record<SettingChange["setting"], string> = {
  launchAtLogin: "general.launch-at-login",
  showInTray: "general.show-in-tray",
  checkForUpdates: "general.check-for-updates",
  theme: "appearance.theme",
  reduceMotion: "appearance.reduce-motion",
  themeId: "appearance.theme-id",
  hotkey: "bar.hotkey",
  popToRootAfter: "bar.pop-to-root-after",
  barSize: "bar.size",
  compactBar: "bar.compact",
  searchHistory: "bar.search-history",
  contextAwareness: "bar.context-awareness",
  hyperKey: "hyper-key.enabled",
  hyperTrigger: "hyper-key.key",
  hyperQuickPress: "hyper-key.quick-press",
  fallbackOrder: "fallbacks.order",
  disabledFallbacks: "fallbacks.disabled",
  clipboardHistory: "clipboard.history",
  keepDays: "clipboard.keep-days",
  maxItems: "clipboard.max-items",
  excludeApps: "clipboard.exclude-apps",
  ignorePasswords: "clipboard.ignore-passwords",
  recognizeClipText: "clipboard.recognize-text",
  fileRoots: "files.roots",
  includeHiddenFiles: "files.include-hidden",
  contentsInRoot: "files.contents-in-root",
  contentIndex: "files.content-index",
  systemContentSearch: "files.system-content-search",
  contentKinds: "files.content-kinds",
  contentMaxMb: "files.content-max-mb",
  contentExcluded: "files.content-excluded",
  pauseOnBattery: "files.pause-on-battery",
  bookmarksInRoot: "browsers.bookmarks-in-root",
  historyInRoot: "browsers.history-in-root",
  shortcutsInRoot: "automations.shortcuts-in-root",
  projectRoots: "developer.project-roots",
  editor: "developer.editor",
  terminal: "developer.terminal",
  contactsEnabled: "contacts.enabled",
  contactFolders: "contacts.folders",
  calendarEnabled: "calendar.enabled",
  calendarFolders: "calendar.folders",
  hiddenCalendars: "calendar.hidden",
  windowGap: "window-management.gap",
  menuItemsInRoot: "window-management.menu-items-in-root",
  notesFolder: "notes.folder",
  notesInRoot: "notes.in-root",
  focusMinutes: "focus.default-minutes",
  focusPreset: "focus.preset",
  focusBlockedApps: "focus.blocked-apps",
  focusDoNotDisturb: "focus.do-not-disturb",
  focusBar: "focus.focus-bar",
  downloadModel: "ai.download-model",
  aiModel: "ai.model",
  translateTo: "ai.translate-to",
  contextLength: "ai.context-length",
  aiThreads: "ai.threads",
  aiGpu: "ai.gpu",
  aiIdleMinutes: "ai.idle-minutes",
  aiMemoryLimit: "ai.memory-limit-gb",
  keepChats: "ai.keep-chats",
  disabledPlugins: "plugins.disabled",
  logLevel: "advanced.log-level",
};

/** The checks the settings file makes, with its messages. */
function check(change: SettingChange): string | null {
  const whole = (value: number, min: number, max: number) =>
    Number.isInteger(value) && value >= min && value <= max
      ? null
      : `must be a whole number from ${min} to ${max}, not ${value}`;
  switch (change.setting) {
    case "keepDays":
      return whole(change.value, 0, 3650);
    case "maxItems":
      return whole(change.value, 1, 100000);
    case "windowGap":
      return whole(change.value, 0, 64);
    case "contextLength":
      return whole(change.value, 1024, 131072);
    case "aiThreads":
      return whole(change.value, 0, 64);
    case "aiIdleMinutes":
      return whole(change.value, 0, 1440);
    case "aiMemoryLimit":
      return whole(change.value, 0, 1024);
    case "focusMinutes":
      return whole(change.value, 1, 720);
    case "notesFolder":
      return change.value === "" || /^(~$|~[/\\]|\/|[A-Za-z]:[/\\])/.test(change.value)
        ? null
        : "must be a full path to a folder, or one starting with ~";
    case "contentMaxMb":
      return whole(change.value, 1, 1024);
    case "popToRootAfter": {
      const seconds = change.value ?? Number.NaN;
      return seconds >= 0 && seconds <= 86400
        ? null
        : `must be a number of seconds from 0 to 86400, not ${seconds}`;
    }
    case "hotkey":
      return change.value === "" ? null : checkHotkey(change.value);
    case "fileRoots":
    case "contentExcluded":
    case "projectRoots":
    case "contactFolders":
    case "calendarFolders": {
      const bad = change.value.find((root) => !/^(~$|~[/\\]|\/|[A-Za-z]:[/\\])/.test(root));
      return bad
        ? `“${bad}” is not a full path; start it with / or ~ (or a drive on Windows)`
        : null;
    }
    default:
      return null;
  }
}

/** The hotkey parser's main rules: one key, and a modifier unless it is a function key. */
function checkHotkey(hotkey: string): string | null {
  const parts = hotkey.split("+");
  const key = parts.at(-1) ?? "";
  const modifiers = parts.slice(0, -1);
  if (!key) return "Add a key to the modifiers";
  const strong = modifiers.some((part) => ["Ctrl", "Alt", "Super", "Cmd"].includes(part));
  if (!strong && !/^F\d+$/.test(key))
    return "Add Ctrl, Alt or Super, or the hotkey would fire while typing";
  return null;
}

function apply(settings: Settings, change: SettingChange): Settings {
  const next: Settings = structuredClone(settings);
  switch (change.setting) {
    case "launchAtLogin":
      next.general.launchAtLogin = change.value;
      break;
    case "showInTray":
      next.general.showInTray = change.value;
      break;
    case "checkForUpdates":
      next.general.checkForUpdates = change.value;
      break;
    case "theme":
      next.appearance.theme = change.value;
      break;
    case "reduceMotion":
      next.appearance.reduceMotion = change.value;
      break;
    case "themeId":
      next.appearance.themeId = change.value;
      break;
    case "hotkey":
      next.bar.hotkey = change.value;
      break;
    case "popToRootAfter":
      next.bar.popToRootAfter = change.value;
      break;
    case "barSize":
      next.bar.size = change.value;
      break;
    case "compactBar":
      next.bar.compact = change.value;
      break;
    case "searchHistory":
      next.bar.searchHistory = change.value;
      break;
    case "contextAwareness":
      next.bar.contextAwareness = change.value;
      break;
    case "hyperKey":
      next.hyperKey.enabled = change.value;
      break;
    case "hyperTrigger":
      next.hyperKey.key = change.value;
      break;
    case "hyperQuickPress":
      next.hyperKey.quickPress = change.value;
      break;
    case "fallbackOrder":
      next.fallbacks.order = change.value;
      break;
    case "disabledFallbacks":
      next.fallbacks.disabled = change.value;
      break;
    case "disabledPlugins":
      next.plugins.disabled = change.value;
      break;
    case "clipboardHistory":
      next.clipboard.history = change.value;
      break;
    case "keepDays":
      next.clipboard.keepDays = change.value;
      break;
    case "maxItems":
      next.clipboard.maxItems = change.value;
      break;
    case "excludeApps":
      next.clipboard.excludeApps = change.value;
      break;
    case "ignorePasswords":
      next.clipboard.ignorePasswords = change.value;
      break;
    case "recognizeClipText":
      next.clipboard.recognizeText = change.value;
      break;
    case "fileRoots":
      next.files.roots = change.value;
      break;
    case "includeHiddenFiles":
      next.files.includeHidden = change.value;
      break;
    case "contentsInRoot":
      next.files.contentsInRoot = change.value;
      break;
    case "contentIndex":
      next.files.contentIndex = change.value;
      break;
    case "systemContentSearch":
      next.files.systemContentSearch = change.value;
      break;
    case "contentKinds":
      next.files.contentKinds = change.value;
      break;
    case "contentMaxMb":
      next.files.contentMaxMb = change.value;
      break;
    case "contentExcluded":
      next.files.contentExcluded = change.value;
      break;
    case "pauseOnBattery":
      next.files.pauseOnBattery = change.value;
      break;
    case "bookmarksInRoot":
      next.browsers.bookmarksInRoot = change.value;
      break;
    case "historyInRoot":
      next.browsers.historyInRoot = change.value;
      break;
    case "shortcutsInRoot":
      next.automations.shortcutsInRoot = change.value;
      break;
    case "projectRoots":
      next.developer.projectRoots = change.value;
      break;
    case "editor":
      next.developer.editor = change.value;
      break;
    case "terminal":
      next.developer.terminal = change.value;
      break;
    case "contactsEnabled":
      next.contacts.enabled = change.value;
      break;
    case "contactFolders":
      next.contacts.folders = change.value;
      break;
    case "calendarEnabled":
      next.calendar.enabled = change.value;
      break;
    case "calendarFolders":
      next.calendar.folders = change.value;
      break;
    case "hiddenCalendars":
      next.calendar.hidden = change.value;
      break;
    case "windowGap":
      next.windowManagement.gap = change.value;
      break;
    case "menuItemsInRoot":
      next.windowManagement.menuItemsInRoot = change.value;
      break;
    case "notesFolder":
      next.notes.folder = change.value;
      break;
    case "notesInRoot":
      next.notes.inRoot = change.value;
      break;
    case "focusMinutes":
      next.focus.defaultMinutes = change.value;
      break;
    case "focusPreset":
      next.focus.preset = change.value || "deep-work";
      break;
    case "focusBlockedApps":
      next.focus.blockedApps = change.value;
      break;
    case "focusDoNotDisturb":
      next.focus.doNotDisturb = change.value;
      break;
    case "focusBar":
      next.focus.focusBar = change.value;
      break;
    case "downloadModel":
      next.ai.downloadModel = change.value;
      break;
    case "aiModel":
      next.ai.model = change.value;
      break;
    case "translateTo":
      next.ai.translateTo = change.value;
      break;
    case "contextLength":
      next.ai.contextLength = change.value;
      break;
    case "aiThreads":
      next.ai.threads = change.value;
      break;
    case "aiGpu":
      next.ai.gpu = change.value;
      break;
    case "aiIdleMinutes":
      next.ai.idleMinutes = change.value;
      break;
    case "aiMemoryLimit":
      next.ai.memoryLimitGb = change.value;
      break;
    case "keepChats":
      next.ai.keepChats = change.value;
      break;
    case "logLevel":
      next.advanced.logLevel = change.value;
      break;
  }
  return next;
}

const MOCK_CALENDARS: Omit<CalendarChoice, "hidden">[] = [
  { id: "work", title: "Work", account: "On This Computer", color: "#3b82f6" },
  { id: "family", title: "Family", account: "On This Computer", color: "#22c55e" },
  {
    id: "/home/ada/.calendars/holidays",
    title: "Holidays",
    account: "/home/ada/.calendars",
    color: "#f97316",
  },
];

/** What the mock reads: the system's stores and a folder of each kind. */
function pimStatus(settings: Settings): PimStatus {
  return {
    contactSources: [
      { name: "Contacts", access: "granted", count: 248, problem: null },
      { name: "vCard Files", access: "granted", count: 12, problem: null },
    ],
    calendarSources: [
      { name: "Calendar", access: "granted", count: 2, problem: null },
      { name: "iCalendar Files", access: "granted", count: 1, problem: null },
    ],
    calendars: MOCK_CALENDARS.map((calendar) => ({
      ...calendar,
      hidden: settings.calendar.hidden.includes(calendar.id),
    })),
    defaultContactFolders: ["/home/ada/.contacts", "/home/ada/.local/share/contacts"],
    defaultCalendarFolders: ["/home/ada/.calendars", "/home/ada/.local/share/calendars"],
  };
}

const BUILT_IN_FALLBACKS: FallbackRow[] = [
  {
    id: "web:search",
    title: "Search the Web",
    subtitle: "Google",
    icon: glyph("globe"),
    enabled: true,
    builtIn: true,
  },
  {
    id: "search-files:search",
    title: "Search Files",
    subtitle: "Find files and folders by name",
    icon: glyph("file-search"),
    enabled: true,
    builtIn: true,
  },
];

const FALLBACK_CANDIDATES: FallbackRow[] = [
  {
    id: "quicklinks:github-search",
    title: "GitHub Search",
    subtitle: "Quicklink",
    icon: glyph("globe"),
    enabled: true,
    builtIn: false,
  },
  {
    id: "quicklinks:wikipedia",
    title: "Wikipedia",
    subtitle: "Quicklink",
    icon: glyph("globe"),
    enabled: true,
    builtIn: false,
  },
];

const INSTALLED_APPS: AppChoice[] = [
  ["1Password", "1password.desktop"],
  ["Bitwarden", "bitwarden.desktop"],
  ["Firefox", "firefox.desktop"],
  ["KeePassXC", "org.keepassxc.KeePassXC.desktop"],
  ["Signal", "signal-desktop.desktop"],
  ["Terminal", "org.gnome.Terminal.desktop"],
  ["Visual Studio Code", "code.desktop"],
  ["Zed", "dev.zed.Zed.desktop"],
].map(([name, id]) => ({ value: name ?? "", name: name ?? "", icon: app(id ?? "") }));

export interface MockSettingsOptions {
  latencyMs?: number;
  settings?: Partial<Settings>;
  /** Installed models, AI commands and how fast downloads go. */
  ai?: MockAiOptions;
  /** Where app updates stand and what a check finds. */
  updates?: MockUpdatesOptions;
  /** Why the hyper key does not work while it is on, if it does not (BAR-14). */
  hyperProblem?: Pick<HyperKeyStatus, "problem" | "permission">;
  /** How global hotkeys reach the app: natively, through the desktop portal or not at all. */
  hotkeySupport?: HotkeySupport;
}

/** The in-memory settings backend for the browser preview, tests and screenshots. */
const saveAction = [
  { id: "save", title: "Save", icon: null, shortcut: null, style: "regular" as const },
];

/** The example plugins of the repository, as the extensions settings list them. */
function mockExtensions(): ExtensionSettings[] {
  return [
    {
      id: "spellbar.issues",
      name: "Issues",
      description: "Search, create and count issues of a tracker.",
      version: "0.1.0",
      folder: "/home/ada/.local/share/spellbar/plugins/spellbar.issues",
      icon: { type: "glyph", name: "blocks" },
      disabled: null,
      secretsInFile: false,
      capabilities: [
        {
          key: "network",
          summary: "Connect to jsonplaceholder.typicode.com",
          warning: false,
          state: "ask",
        },
        { key: "clipboard", summary: "Write to the clipboard", warning: false, state: "allow" },
      ],
      preferences: {
        description: null,
        loading: false,
        actions: saveAction,
        fields: [
          {
            type: "passwordField",
            id: "token",
            title: "API Token",
            placeholder: "Set",
            info: null,
            defaultValue: "",
            required: true,
          },
          {
            type: "textField",
            id: "author",
            title: "Author",
            placeholder: null,
            info: null,
            defaultValue: "Ada",
            required: false,
          },
        ],
      },
      commands: [
        {
          name: "search-issues",
          title: "Search Issues",
          mode: "view",
          intervalSecs: null,
          command: null,
          preferences: {
            description: null,
            loading: false,
            actions: saveAction,
            fields: [
              {
                type: "checkbox",
                id: "search-issues:showClosed",
                title: "Closed Issues",
                label: "Show closed issues",
                info: null,
                defaultValue: false,
              },
            ],
          },
        },
        {
          name: "count-open",
          title: "Count Open Issues",
          mode: "background",
          intervalSecs: 60,
          command: null,
          preferences: { description: null, loading: false, actions: saveAction, fields: [] },
        },
        {
          name: "issues-menu",
          title: "Issues Menu",
          mode: "tray",
          intervalSecs: 300,
          command: null,
          preferences: { description: null, loading: false, actions: saveAction, fields: [] },
        },
      ],
    },
  ];
}

export function createMockSettingsBackend({
  latencyMs = 0,
  settings: overrides = {},
  ai: aiOptions = {},
  updates: updateOptions = {},
  hyperProblem,
  hotkeySupport = "native",
}: MockSettingsOptions = {}): SettingsBackend & {
  /** How many times the window asked to restart into an update. */
  updateRestarts(): number;
  /** Simulates a hand edit of settings.toml: new values, problems or a syntax error. */
  handEdit(edit: {
    settings?: Settings;
    problems?: Problem[];
    error?: string | null;
    overrides?: Override[];
  }): void;
  /** Simulates a hand edit of commands.toml. */
  editCommands(change: (groups: CommandGroup[]) => void): void;
  /** The current settings, as the file has them. */
  current(): Settings;
  /** The pages the window was asked to show. */
  showPage(page: string, row?: string | null): void;
  /** Simulates a `spellbar://store/…` link. */
  openStoreTarget(target: StoreTarget): void;
  /** Simulates Edit Workflow in the bar. */
  showWorkflow(id: string | null): void;
  /** Makes the next git sync find a conflict. */
  conflictNext(): void;
  /** What the window put on the clipboard, oldest first. */
  copied(): string[];
} {
  let state: SettingsState = {
    settings: { ...structuredClone(DEFAULT_SETTINGS), ...overrides },
    problems: [],
    error: null,
    path: "/home/ada/.config/spellbar/settings.toml",
    os: "linux",
    machine: "ada-laptop",
    pinned: [],
    overrides: [],
  };
  const groups = initialGroups();
  const extensions = mockExtensions();
  const store = createMockStore();
  const ai = createMockAi(aiOptions);
  const themes = createMockThemes({
    inUse: () => state.settings.appearance.themeId,
    forget: () => {
      state = {
        ...state,
        settings: apply(state.settings, { setting: "themeId", value: "spellbar.default" }),
      };
      queueMicrotask(announce);
    },
  });
  const privacy = createMockPrivacy((ids) => {
    state = {
      ...state,
      settings: { ...state.settings, plugins: { ...state.settings.plugins, disabled: ids } },
    };
    announce();
  });
  let clips = 42;
  let pinned = 3;
  let ignoreRules = "# Files and folders that file search leaves out.\n*.log\n/Downloads/\n";
  let focusPresets: FocusPreset[] = structuredClone(FOCUS_PRESETS);
  let windowCommands: WindowCommandFields[] = structuredClone(WINDOW_COMMANDS);
  let windowLayouts: WindowLayoutFields[] = structuredClone(WINDOW_LAYOUTS);
  const copied: string[] = [];
  const scriptFolders = [
    { path: "/home/ada/.config/spellbar/scripts", isDefault: true, problem: null },
  ];
  const settingsListeners = new Set<(state: SettingsState) => void>();
  const commandListeners = new Set<() => void>();
  const pageListeners = new Set<(page: string, row: string | null) => void>();
  const wait = () =>
    latencyMs ? new Promise((resolve) => setTimeout(resolve, latencyMs)) : Promise.resolve();
  const updates = createMockUpdates(() => wait().then(() => undefined), updateOptions);
  const workflows = createMockWorkflows(() => wait().then(() => undefined));
  const library = createMockLibrary(
    () => wait().then(() => undefined),
    () => announceCommands(),
  );
  const sync = createMockSync(() => wait().then(() => undefined));
  const listen = <T>(set: Set<T>, listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };
  const announce = () => {
    for (const listener of settingsListeners) listener(state);
  };
  const announceCommands = () => {
    for (const listener of commandListeners) listener();
  };
  const allRows = () => groups.flatMap((group) => group.commands);
  // Quick keys the mock suggests while the command has no alias and was not dismissed.
  const quickKeys: QuickKeyRow[] = [
    {
      id: "apps:org.keepassxc.KeePassXC.desktop",
      title: "KeePassXC",
      subtitle: null,
      icon: app("org.keepassxc.KeePassXC.desktop"),
      alias: "ke",
      typed: "keepass",
      picks: 14,
    },
    {
      id: "spellbar:emoji",
      title: "Search Emoji & Symbols",
      subtitle: null,
      icon: glyph("smile"),
      alias: "ses",
      typed: "emoji",
      picks: 9,
    },
  ];
  const dismissedQuickKeys = new Set<string>();
  const findRow = (itemId: string) => {
    const found = allRows().find((candidate) => candidate.id === itemId);
    if (!found) throw { kind: "notFound", message: `Nothing found for “${itemId}”` };
    return found;
  };

  return {
    async state() {
      await wait();
      return state;
    },
    async update(change) {
      await wait();
      if (state.error)
        throw { kind: "failed", message: `The file has an error; fix it first: ${state.error}` };
      if (change.setting === "hotkey" && change.value) {
        const owner = allRows().find((candidate) => candidate.hotkey === change.value);
        if (owner) invalid(`${change.value} already runs ${owner.title}`);
      }
      const problem = check(change);
      if (problem) invalid(problem);
      const key = KEYS[change.setting];
      state = {
        ...state,
        settings: apply(state.settings, change),
        problems: state.problems.filter((existing) => existing.key !== key),
      };
      queueMicrotask(announce);
      // Like the app: asking for the model downloads the recommended one.
      if (change.setting === "downloadModel" && change.value) {
        const models = await ai.aiState();
        if (!models.models.some((model) => model.status.state === "installed"))
          void ai.downloadModel(models.recommended ?? "chat-small");
      }
      return state;
    },
    async hotkeySupport() {
      await wait();
      return hotkeySupport;
    },
    async configureDesktopHotkeys() {
      await wait();
    },
    async removeOverride(key) {
      await wait();
      state = { ...state, overrides: state.overrides.filter((other) => other.key !== key) };
      queueMicrotask(announce);
      return state;
    },
    async commandList() {
      await wait();
      return structuredClone(groups);
    },
    async setAlias(itemId, alias) {
      await wait();
      const target = findRow(itemId);
      if (alias === null) {
        target.alias = null;
      } else {
        const trimmed = alias.trim();
        if (!trimmed) invalid("Enter an alias");
        if (/\s/.test(trimmed)) invalid("An alias can't contain spaces");
        const owner = allRows().find(
          (candidate) =>
            candidate.id !== itemId &&
            [candidate.alias, candidate.ownAlias].some(
              (other) => other?.toLowerCase() === trimmed.toLowerCase(),
            ),
        );
        if (owner) invalid(`“${trimmed}” is already the alias of ${owner.title}`);
        target.alias = trimmed;
      }
      queueMicrotask(announceCommands);
    },
    async quickKeySuggestions() {
      await wait();
      return quickKeys.filter(
        (row) =>
          !dismissedQuickKeys.has(row.id) &&
          !allRows().some((candidate) => candidate.id === row.id && candidate.alias),
      );
    },
    async dismissQuickKey(itemId) {
      await wait();
      dismissedQuickKeys.add(itemId);
    },
    async setHotkey(itemId, hotkey, mode: HotkeyMode) {
      await wait();
      const target = findRow(itemId);
      if (hotkey === null) {
        target.hotkey = null;
        target.hotkeyMode = "open";
      } else {
        const problem = checkHotkey(hotkey);
        if (problem) invalid(problem);
        if (hotkey === state.settings.bar.hotkey) invalid(`${hotkey} opens Spellbar`);
        const owner = allRows().find(
          (candidate) => candidate.id !== itemId && candidate.hotkey === hotkey,
        );
        if (owner) invalid(`${hotkey} already runs ${owner.title}`);
        target.hotkey = hotkey;
        target.hotkeyMode = mode;
      }
      queueMicrotask(announceCommands);
    },
    async setEnabled(itemId, enabled) {
      await wait();
      findRow(itemId).enabled = enabled;
      queueMicrotask(announceCommands);
    },
    async setLaunch(itemId, launch) {
      await wait();
      const target = findRow(itemId);
      if (!target.launch) invalid("Only applications have launch settings");
      const names = new Set<string>();
      for (const preset of launch.presets) {
        const name = preset.name?.trim() ?? "";
        if (!name) invalid("Give the preset a name");
        if (names.has(name)) invalid(`Two presets are called “${name}”`);
        names.add(name);
      }
      for (const preset of [launch.default, ...launch.presets]) {
        for (const line of preset.environment.split("\n")) {
          if (line.trim() && !line.includes("="))
            invalid(`Write each environment variable as NAME=value, not “${line.trim()}”`);
        }
        if ((preset.arguments.match(/"/g)?.length ?? 0) % 2)
          invalid("A quote in the arguments is not closed");
        if (preset.administrator && !target.launch.canRunElevated)
          invalid("This app can't run as administrator");
      }
      target.launch = {
        ...launch,
        presets: launch.presets.map((preset: LaunchPresetForm) => ({
          ...preset,
          name: preset.name?.trim() ?? null,
        })),
        canRunElevated: target.launch.canRunElevated,
      };
      queueMicrotask(announceCommands);
    },
    async fallbackList() {
      await wait();
      const { order, disabled } = state.settings.fallbacks;
      const known = [...BUILT_IN_FALLBACKS, ...FALLBACK_CANDIDATES];
      const listed = order
        .map((id) => known.find((candidate) => candidate.id === id))
        .filter((candidate): candidate is FallbackRow => candidate !== undefined);
      const rest = BUILT_IN_FALLBACKS.filter((candidate) => !order.includes(candidate.id));
      const fallbacks = [...listed, ...rest].map((candidate) => ({
        ...candidate,
        enabled: !disabled.includes(candidate.id),
      }));
      return {
        fallbacks,
        candidates: FALLBACK_CANDIDATES.filter(
          (candidate) => !fallbacks.some((shown) => shown.id === candidate.id),
        ),
      };
    },
    async clipboardStatus() {
      await wait();
      return { available: true, watching: state.settings.clipboard.history, clips, pinned };
    },
    async clearClipboard(keepPinned) {
      await wait();
      const deleted = keepPinned ? clips - pinned : clips;
      clips -= deleted;
      if (!keepPinned) pinned = 0;
      return deleted;
    },
    async installedApps() {
      await wait();
      return INSTALLED_APPS;
    },
    async fileIndexStatus(): Promise<FileIndexStatus> {
      await wait();
      return {
        phase: "ready",
        entries: 184_213,
        watching: true,
        limitReached: false,
        defaultRoots: ["/home/ada"],
        ignorePath: "/home/ada/.config/spellbar/file-index.ignore",
        contentIndex: { name: "LocalSearch", available: true, problem: null },
        ownContentIndex: state.settings.files.contentIndex
          ? { phase: "ready", indexed: 12_874, pending: 0, failed: 23, diskBytes: 48_234_496 }
          : { phase: "off", indexed: 0, pending: 0, failed: 0, diskBytes: 0 },
        ocr: { engine: "Tesseract", available: true, problem: null },
      };
    },
    async readableBrowsers() {
      await wait();
      const all = [
        "Google Chrome",
        "Safari",
        "Firefox",
        "Microsoft Edge",
        "Brave",
        "Arc",
        "Vivaldi",
        "Chromium",
      ];
      return all.filter(
        (name) =>
          (name !== "Safari" || state.os === "macos") && (name !== "Arc" || state.os !== "linux"),
      );
    },
    async browserSources() {
      await wait();
      return [
        { browser: "Firefox", profile: "", bookmarks: 214, problem: null },
        { browser: "Google Chrome", profile: "Personal", bookmarks: 87, problem: null },
        { browser: "Google Chrome", profile: "Work", bookmarks: 12, problem: null },
      ];
    },
    async pimStatus() {
      await wait();
      return pimStatus(state.settings);
    },
    async requestPimAccess() {
      await wait();
      return pimStatus(state.settings);
    },
    async developerTools() {
      await wait();
      const pick = (configured: string, fallback: string) =>
        INSTALLED_APPS.find((app) => app.value === (configured || fallback)) ?? null;
      return {
        editor: pick(state.settings.developer.editor, "Visual Studio Code"),
        terminal: pick(state.settings.developer.terminal, "Terminal"),
        defaultRoots: ["/home/ada/code", "/home/ada/Projects"],
      };
    },
    async rebuildFileIndex() {
      await wait();
    },
    async rebuildContentIndex() {
      await wait();
    },
    async ignoreRules() {
      await wait();
      return ignoreRules;
    },
    async saveIgnoreRules(rules) {
      await wait();
      ignoreRules = rules;
    },
    async pickFolder() {
      await wait();
      return "/home/ada/Projects";
    },
    async notesFolder() {
      await wait();
      return state.settings.notes.folder || "/home/ada/.local/share/spellbar/notes";
    },
    async revealNotesFolder() {
      await wait();
    },
    async focusPresets() {
      await wait();
      return {
        presets: structuredClone(focusPresets),
        categories: FOCUS_CATEGORIES,
        doNotDisturb: true,
        file: "/home/ada/.config/spellbar/focus-presets.json",
      };
    },
    async saveFocusPreset(preset) {
      await wait();
      const name = preset.name.trim();
      if (!name) throw { kind: "invalidArgument", message: "Give the preset a name" };
      let saved: FocusPreset;
      const index = focusPresets.findIndex((other) => preset.id && other.id === preset.id);
      if (index >= 0) {
        saved = { ...preset, name };
        focusPresets[index] = saved;
      } else {
        const base =
          name
            .toLowerCase()
            .replace(/[^a-z0-9]+/g, "-")
            .replace(/^-|-$/g, "") || "preset";
        let id = base;
        for (let n = 2; focusPresets.some((other) => other.id === id); n++) id = `${base}-${n}`;
        saved = { ...preset, id, name };
        focusPresets = [...focusPresets, saved];
      }
      return structuredClone(saved);
    },
    async removeFocusPreset(id) {
      await wait();
      focusPresets = focusPresets.filter((preset) => preset.id !== id);
    },
    async windowLayouts(): Promise<WindowLayouts> {
      await wait();
      return {
        commands: structuredClone(windowCommands),
        layouts: structuredClone(windowLayouts),
        problems: [],
        displays: WINDOW_DISPLAYS,
        positions: WINDOW_POSITIONS,
        file: "/home/ada/.config/spellbar/window-layouts.toml",
      };
    },
    async saveWindowCommand(command) {
      await wait();
      const name = command.name.trim();
      if (!name) throw { kind: "invalidArgument", message: "Give the command a name" };
      const saved = { ...command, name, id: command.id || uniqueId(name, windowCommands) };
      windowCommands = command.id
        ? windowCommands.map((other) => (other.id === command.id ? saved : other))
        : [...windowCommands, saved];
      return structuredClone(saved);
    },
    async removeWindowCommand(id) {
      await wait();
      windowCommands = windowCommands.filter((command) => command.id !== id);
    },
    async saveWindowLayout(layout) {
      await wait();
      const name = layout.name.trim();
      if (!name) throw { kind: "invalidArgument", message: "Give the layout a name" };
      if (!layout.slots.length)
        throw { kind: "invalidArgument", message: "Add at least one window" };
      const saved = { ...layout, name, id: layout.id || uniqueId(name, windowLayouts) };
      windowLayouts = layout.id
        ? windowLayouts.map((other) => (other.id === layout.id ? saved : other))
        : [...windowLayouts, saved];
      return structuredClone(saved);
    },
    async removeWindowLayout(id) {
      await wait();
      windowLayouts = windowLayouts.filter((layout) => layout.id !== id);
    },
    async captureWindowLayout(name) {
      await wait();
      return {
        id: "",
        name,
        slots: [
          slot("app", "code.desktop", "primary", {
            x: "0%",
            y: "0%",
            width: "60%",
            height: "100%",
          }),
          slot("app", "org.gnome.Terminal.desktop", "primary", {
            x: "60%",
            y: "0%",
            width: "40%",
            height: "100%",
          }),
        ],
      };
    },
    async librarySummary(): Promise<LibrarySummary> {
      await wait();
      return {
        snippets: library.snippetCount(),
        quicklinks: library.quicklinkCount(),
        scripts: 4,
        scriptFolders: structuredClone(scriptFolders),
        problems: [],
      };
    },
    async copyText(text) {
      await wait();
      copied.push(text);
    },
    async addScriptFolder(path) {
      await wait();
      if (scriptFolders.some((folder) => folder.path === path))
        throw { kind: "failed", message: `${path} is already a script folder` };
      scriptFolders.push({ path, isDefault: false, problem: null });
    },
    async removeScriptFolder(path) {
      await wait();
      const index = scriptFolders.findIndex((folder) => folder.path === path && !folder.isDefault);
      if (index >= 0) scriptFolders.splice(index, 1);
    },
    async openConfigFile() {
      await wait();
    },
    async resetAllRanking() {
      await wait();
    },
    async hyperKeyStatus() {
      await wait();
      if (!state.settings.hyperKey.enabled)
        return { active: false, problem: null, permission: null };
      return hyperProblem
        ? { active: false, ...hyperProblem }
        : { active: true, problem: null, permission: null };
    },
    async requestPermission(permission) {
      await wait();
      return { permission, granted: false, restartNeeded: false };
    },
    async extensionList() {
      await wait();
      const rows = allRows();
      return structuredClone(extensions).map((extension) => ({
        ...extension,
        commands: extension.commands.map((command) => ({
          ...command,
          command: rows.find((row) => row.id === `plugins:${extension.id}/${command.name}`) ?? null,
        })),
      }));
    },
    async saveExtensionPreferences(plugin, command, values) {
      await wait();
      const extension = extensions.find((candidate) => candidate.id === plugin);
      if (!extension) throw { kind: "notFound", message: `${plugin} is not loaded` };
      const form =
        command === null
          ? extension.preferences
          : extension.commands.find((candidate) => candidate.name === command)?.preferences;
      for (const field of form?.fields ?? []) {
        if (!("id" in field) || !Object.hasOwn(values, field.id)) continue;
        const value = values[field.id];
        if (field.type === "passwordField") {
          if (value === "") continue;
          field.placeholder = "Set";
        } else if (field.type === "checkbox") {
          field.defaultValue = value === true;
        } else if ("defaultValue" in field && typeof value === "string") {
          if ("required" in field && field.required && !value.trim())
            return {
              message: null,
              fields: [{ field: field.id, message: `${field.title} is required` }],
            };
          field.defaultValue = value;
        }
      }
      return null;
    },
    async setExtensionCapability(plugin, key, decision) {
      await wait();
      const capability = extensions
        .find((candidate) => candidate.id === plugin)
        ?.capabilities.find((candidate) => candidate.key === key);
      if (capability) capability.state = decision;
      privacy.setCapability(plugin, key, decision);
    },
    async pickFiles(_title, multiple, directories) {
      await wait();
      if (directories) return ["/home/ada/Projects"];
      return multiple ? ["/home/ada/notes.md", "/home/ada/todo.txt"] : ["/home/ada/notes.md"];
    },
    async privacyOverview() {
      await wait();
      return privacy.overview();
    },
    async privacyAudit(query, limit) {
      await wait();
      return privacy.audit(query, limit);
    },
    async exportPrivacyAudit(query) {
      await wait();
      return privacy.exportCount(query);
    },
    async clearPluginData(plugin) {
      await wait();
      privacy.clearData(plugin);
    },
    async forgetPluginApprovals(plugin) {
      await wait();
      privacy.forget(plugin);
    },
    async setPluginEnabled(plugin, enabled) {
      await wait();
      privacy.setEnabled(plugin, enabled);
    },
    async clearDataStore(kind) {
      await wait();
      privacy.clearStore(kind);
    },
    async appInfo() {
      await wait();
      return {
        version: "0.1.0",
        configDir: "/home/ada/.config/spellbar",
        dataDir: "/home/ada/.local/share/spellbar",
      };
    },
    updateState: updates.updateState,
    checkForUpdates: updates.checkForUpdates,
    installUpdate: updates.installUpdate,
    restartToUpdate: updates.restartToUpdate,
    onUpdateChanged: updates.onUpdateChanged,
    updateRestarts: updates.restarts,
    copied: () => [...copied],
    ...store,
    ...ai,
    async setToolPolicy(key, policy) {
      const tools = await ai.setToolPolicy(key, policy);
      const tool = tools.find((candidate) => candidate.key === key);
      if (tool) privacy.setToolPolicy(key, tool.policy);
      return tools;
    },
    ...themes,
    ...workflows,
    ...library,
    ...sync,
    async pinSettingsTable(table, pinned) {
      await wait();
      state = {
        ...state,
        pinned: pinned
          ? [...state.pinned.filter((entry) => entry !== table), table]
          : state.pinned.filter((entry) => entry !== table),
      };
      announce();
    },
    async storeCatalogue() {
      return { ...(await store.storeCatalogue()), themes: themes.catalogueThemes() };
    },
    async openUrl() {},
    async openOnboarding() {
      await wait();
    },
    onSettingsChanged: (listener) => listen(settingsListeners, listener),
    onCommandsChanged: (listener) => listen(commandListeners, listener),
    onShowPage: (listener) => listen(pageListeners, listener),
    iconUrl: () => null,
    handEdit({ settings, problems, error, overrides }) {
      state = {
        ...state,
        settings: settings ?? state.settings,
        problems: problems ?? state.problems,
        error: error === undefined ? state.error : error,
        overrides: overrides ?? state.overrides,
      };
      announce();
    },
    editCommands(change) {
      change(groups);
      announceCommands();
    },
    current: () => state.settings,
    showPage(page, row = null) {
      for (const listener of pageListeners) listener(page, row);
    },
  };
}

/** The built-in focus categories, as the main process lists them. */
/** An identifier from a name that no entry of `list` has, as the layouts file makes them. */
function uniqueId(name: string, list: readonly { id: string }[]): string {
  const base =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "entry";
  let id = base;
  for (let n = 2; list.some((other) => other.id === id); n++) id = `${base}-${n}`;
  return id;
}

function slot(
  kind: string,
  target: string,
  display: string,
  region: WindowCommandFields["region"] | null,
  position = "",
  title = "",
): WindowLayoutFields["slots"][number] {
  return {
    kind,
    target,
    title,
    display,
    position,
    region: region ?? { x: "0%", y: "0%", width: "100%", height: "100%" },
  };
}

const FULL = { x: "0%", y: "0%", width: "100%", height: "100%" };

export const WINDOW_COMMANDS: WindowCommandFields[] = [
  {
    id: "left-60",
    name: "Left 60%",
    display: "current",
    position: "",
    region: { x: "0%", y: "0%", width: "60%", height: "100%" },
    gap: null,
  },
  {
    id: "right-half-on-2",
    name: "Right Half on Display 2",
    display: "2",
    position: "right-half",
    region: FULL,
    gap: 12,
  },
];

export const WINDOW_LAYOUTS: WindowLayoutFields[] = [
  {
    id: "coding",
    name: "Coding",
    slots: [
      slot("app", "code.desktop", "primary", { x: "0%", y: "0%", width: "65%", height: "100%" }),
      slot("app", "org.gnome.Terminal.desktop", "primary", {
        x: "65%",
        y: "0%",
        width: "35%",
        height: "100%",
      }),
      slot("url", "https://docs.rs", "2", null, "maximize", "Docs.rs"),
    ],
  },
];

export const WINDOW_DISPLAYS: WindowLayouts["displays"] = [
  {
    number: 1,
    x: 0,
    y: 0,
    width: 1920,
    height: 1080,
    workX: 0,
    workY: 32,
    workWidth: 1920,
    workHeight: 1048,
  },
  {
    number: 2,
    x: 1920,
    y: -180,
    width: 2560,
    height: 1440,
    workX: 0,
    workY: 0,
    workWidth: 2560,
    workHeight: 1440,
  },
];

export const WINDOW_POSITIONS: WindowLayouts["positions"] = [
  ["left-half", "Left Half"],
  ["right-half", "Right Half"],
  ["top-half", "Top Half"],
  ["bottom-half", "Bottom Half"],
  ["first-third", "First Third"],
  ["center-third", "Center Third"],
  ["last-third", "Last Third"],
  ["first-two-thirds", "First Two Thirds"],
  ["center-two-thirds", "Center Two Thirds"],
  ["last-two-thirds", "Last Two Thirds"],
  ["top-left-quarter", "Top Left Quarter"],
  ["top-right-quarter", "Top Right Quarter"],
  ["bottom-left-quarter", "Bottom Left Quarter"],
  ["bottom-right-quarter", "Bottom Right Quarter"],
  ["top-left-sixth", "Top Left Sixth"],
  ["top-center-sixth", "Top Center Sixth"],
  ["top-right-sixth", "Top Right Sixth"],
  ["bottom-left-sixth", "Bottom Left Sixth"],
  ["bottom-center-sixth", "Bottom Center Sixth"],
  ["bottom-right-sixth", "Bottom Right Sixth"],
  ["maximize", "Maximize"],
  ["almost-maximize", "Almost Maximize"],
  ["maximize-height", "Maximize Height"],
  ["center", "Center"],
  ["reasonable-size", "Reasonable Size"],
].map(([name, title]) => ({ name: name ?? "", title: title ?? "" }));

export const FOCUS_CATEGORIES: FocusCategory[] = [
  {
    id: "social",
    name: "Social Media",
    apps: [],
    sites: ["facebook.com", "instagram.com", "x.com", "reddit.com", "linkedin.com", "tiktok.com"],
  },
  {
    id: "video",
    name: "Video & Streaming",
    apps: ["Netflix", "Twitch"],
    sites: ["youtube.com", "netflix.com", "twitch.tv"],
  },
  { id: "news", name: "News", apps: [], sites: ["news.ycombinator.com", "cnn.com", "bbc.com"] },
  { id: "games", name: "Games", apps: ["Steam"], sites: [] },
  { id: "shopping", name: "Shopping", apps: [], sites: ["amazon.com", "ebay.com"] },
  { id: "chat", name: "Chat", apps: ["Slack", "Discord", "Telegram"], sites: [] },
];

/** The presets a new install starts with. */
export const FOCUS_PRESETS: FocusPreset[] = [
  {
    id: "deep-work",
    name: "Deep Work",
    mode: "block",
    categories: ["social", "video", "news", "games", "shopping"],
    apps: [],
    sites: [],
  },
  {
    id: "no-chat",
    name: "Deep Work, No Chat",
    mode: "block",
    categories: ["social", "video", "news", "games", "shopping", "chat"],
    apps: [],
    sites: [],
  },
];
