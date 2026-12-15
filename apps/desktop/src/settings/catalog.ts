/**
 * The settings window's pages and every setting on them, for the sidebar and for search
 * (SET-1). Each entry's `id` is the anchor of its row (`setting-<id>`), so a search result
 * can scroll to it and focus its control.
 */

export type PageId =
  | "general"
  | "appearance"
  | "commands"
  | "fallbacks"
  | "clipboard"
  | "files"
  | "browsers"
  | "developer"
  | "contacts-calendar"
  | "window-management"
  | "notes"
  | "focus"
  | "snippets"
  | "quicklinks"
  | "scripts"
  | "workflows"
  | "ai"
  | "extensions"
  | "store"
  | "privacy"
  | "sync"
  | "advanced"
  | "about";

export interface Page {
  id: PageId;
  title: string;
  /** Glyph name from `@spellbar/ui`. */
  glyph: string;
}

/** The pages in sidebar order. Links and the command line use the same IDs. */
export const PAGES: readonly Page[] = [
  { id: "general", title: "General", glyph: "settings" },
  { id: "appearance", title: "Appearance", glyph: "palette" },
  { id: "commands", title: "Commands", glyph: "command" },
  { id: "fallbacks", title: "Fallback Commands", glyph: "list-checks" },
  { id: "clipboard", title: "Clipboard", glyph: "clipboard" },
  { id: "files", title: "Files", glyph: "folder" },
  { id: "browsers", title: "Browsers", glyph: "bookmark" },
  { id: "developer", title: "Developer", glyph: "git-branch" },
  { id: "contacts-calendar", title: "Contacts & Calendar", glyph: "calendar" },
  { id: "window-management", title: "Window Management", glyph: "layout-grid" },
  { id: "notes", title: "Notes", glyph: "sticky-note" },
  { id: "focus", title: "Focus", glyph: "target" },
  { id: "snippets", title: "Snippets", glyph: "text" },
  { id: "quicklinks", title: "Quicklinks", glyph: "globe" },
  { id: "scripts", title: "Scripts & Automations", glyph: "script" },
  { id: "workflows", title: "Workflows", glyph: "workflow" },
  { id: "ai", title: "AI", glyph: "sparkles" },
  { id: "extensions", title: "Extensions", glyph: "blocks" },
  { id: "store", title: "Store", glyph: "store" },
  { id: "privacy", title: "Privacy", glyph: "shield" },
  { id: "sync", title: "Sync & Backup", glyph: "cloud" },
  { id: "advanced", title: "Advanced", glyph: "wrench" },
  { id: "about", title: "About", glyph: "info" },
];

export function isPageId(value: string | null | undefined): value is PageId {
  return PAGES.some((page) => page.id === value);
}

export function pageTitle(id: PageId): string {
  return PAGES.find((page) => page.id === id)?.title ?? id;
}

/** One setting, as search finds it. */
export interface SettingEntry {
  /** Anchor of the setting's row; empty for a page itself, which opens at its top. */
  id: string;
  page: PageId;
  label: string;
  /** Other words it is found by. */
  keywords: readonly string[];
}

const entry = (page: PageId, id: string, label: string, keywords: string[] = []) => ({
  id,
  page,
  label,
  keywords,
});

/** Every setting, in page order. */
export const SETTINGS: readonly SettingEntry[] = [
  entry("general", "hotkey", "Spellbar Hotkey", ["shortcut", "open", "toggle", "keyboard", "key"]),
  entry("general", "launch-at-login", "Launch at Login", ["startup", "autostart", "boot"]),
  entry("general", "show-in-tray", "Show in Menu Bar or Tray", ["tray", "icon", "menu bar"]),
  entry("general", "pop-to-root", "Return to Root Search", [
    "pop to root",
    "reset",
    "delay",
    "remember",
  ]),
  entry("general", "search-history", "Search History", ["history", "previous", "recent searches"]),
  entry("general", "context-awareness", "Context Awareness", [
    "frontmost app",
    "suggestions",
    "repository",
    "website",
    "selection",
  ]),
  entry("general", "hyper-key", "Hyper Key", [
    "caps lock",
    "modifier",
    "remap",
    "keyboard",
    "escape",
  ]),
  entry("general", "hyper-key-key", "Trigger Key", [
    "hyper key",
    "caps lock",
    "right control",
    "right alt",
    "right option",
    "right command",
    "key",
  ]),
  entry("general", "hyper-key-quick-press", "Quick Press", [
    "hyper key",
    "escape",
    "tap",
    "press alone",
  ]),
  entry("appearance", "theme", "Appearance", ["dark", "light", "mode", "system"]),
  entry("appearance", "reduce-motion", "Reduce Motion", ["animation", "accessibility", "motion"]),
  entry("appearance", "bar-size", "Interface Size", [
    "size",
    "larger",
    "bigger",
    "zoom",
    "text size",
    "accessibility",
  ]),
  entry("appearance", "compact-bar", "Compact Mode", ["compact", "minimal", "search field only"]),
  entry("appearance", "themes", "Theme", [
    "theme",
    "color",
    "colors",
    "high contrast",
    "accessibility",
    "editor",
    "accent",
    "font",
  ]),
  entry("commands", "quick-keys", "Suggested Quick Keys", [
    "alias",
    "abbreviation",
    "shortcut",
    "suggestions",
    "keystrokes",
  ]),
  entry("commands", "commands", "Aliases and Hotkeys", [
    "alias",
    "hotkey",
    "shortcut",
    "disable",
    "hide",
    "extensions",
    "applications",
  ]),
  entry("fallbacks", "fallbacks", "Fallback Commands", [
    "fallback",
    "web search",
    "order",
    "use with",
  ]),
  entry("clipboard", "clipboard-history", "Clipboard History", ["record", "copy", "history"]),
  entry("clipboard", "keep-days", "Keep Clips For", ["retention", "days", "period", "delete"]),
  entry("clipboard", "max-items", "Most Clips Kept", ["limit", "items", "size"]),
  entry("clipboard", "ignore-passwords", "Ignore Passwords", [
    "concealed",
    "password manager",
    "privacy",
    "secret",
  ]),
  entry("clipboard", "exclude-apps", "Ignored Applications", [
    "exclude",
    "privacy",
    "apps",
    "blocklist",
  ]),
  entry("clipboard", "recognize-text", "Text in Images", [
    "ocr",
    "qr code",
    "screenshot",
    "recognize",
  ]),
  entry("clipboard", "clear-history", "Clear Clipboard History", ["delete", "erase", "wipe"]),
  entry("files", "roots", "Indexed Folders", ["roots", "file search", "index", "folders"]),
  entry("files", "include-hidden", "Hidden Files", ["dotfiles", "hidden", "index"]),
  entry("files", "contents-in-root", "File Contents in Root Search", [
    "content",
    "inside files",
    "full text",
    "index",
    "root search",
  ]),
  entry("files", "ignore-rules", "Excluded Files and Folders", [
    "ignore",
    "exclusions",
    "gitignore",
    "patterns",
  ]),
  entry("files", "reindex", "Rebuild Index", ["reindex", "crawl", "refresh", "status"]),
  entry("files", "system-content-search", "System Content Index", [
    "content",
    "operating system",
    "full text",
  ]),
  entry("files", "content-index", "Spellbar's Content Index", [
    "full text",
    "inside files",
    "pdf",
    "documents",
    "ocr",
  ]),
  entry("files", "content-index-status", "Rebuild Content Index", ["reindex", "status", "refresh"]),
  entry("files", "content-kinds", "Files It Reads", [
    "pdf",
    "word",
    "excel",
    "powerpoint",
    "code",
    "markdown",
    "images",
    "ocr",
  ]),
  entry("files", "content-max-mb", "Largest File Read", ["size", "limit", "megabytes"]),
  entry("files", "pause-on-battery", "Pause on Battery", ["power", "laptop", "energy"]),
  entry("files", "content-excluded", "Folders Not Read", ["exclusions", "privacy", "skip"]),
  entry("browsers", "bookmarks-in-root", "Bookmarks", ["browser", "favorites", "root search"]),
  entry("browsers", "history-in-root", "Browser History", ["visited", "privacy", "root search"]),
  entry("browsers", "browser-sources", "Profiles Found", ["chrome", "firefox", "safari", "edge"]),
  entry("developer", "project-roots", "Project Folders", [
    "git",
    "repositories",
    "code",
    "projects",
  ]),
  entry("developer", "editor", "Editor", ["ide", "code", "open projects"]),
  entry("developer", "terminal", "Terminal", ["ssh", "shell", "console"]),
  entry("contacts-calendar", "contacts-enabled", "Contacts", [
    "address book",
    "people",
    "email",
    "phone",
    "root search",
  ]),
  entry("contacts-calendar", "contact-folders", "vCard Folders", [
    "vcf",
    "carddav",
    "vdirsyncer",
    "sync",
    "folders",
  ]),
  entry("contacts-calendar", "contact-sources", "Address Books", [
    "access",
    "permission",
    "sources",
  ]),
  entry("contacts-calendar", "calendar-enabled", "Calendar", [
    "schedule",
    "agenda",
    "meetings",
    "join",
    "events",
  ]),
  entry("contacts-calendar", "calendars", "Calendars Shown", [
    "hide",
    "hidden",
    "choose",
    "colors",
  ]),
  entry("contacts-calendar", "calendar-folders", "iCalendar Folders", [
    "ics",
    "caldav",
    "vdirsyncer",
    "sync",
    "folders",
  ]),
  entry("window-management", "gap", "Gap Between Windows", ["margin", "padding", "spacing"]),
  entry("window-management", "window-commands", "Custom Window Commands", [
    "position",
    "size",
    "region",
    "percent",
    "display",
    "monitor",
  ]),
  entry("window-management", "window-layouts", "Window Layouts", [
    "arrangement",
    "workspace",
    "apps",
    "multiple windows",
    "save layout",
  ]),
  entry("window-management", "menu-items-in-root", "Menu Items in Root Search", [
    "menu bar",
    "search menus",
    "menu commands",
  ]),
  entry("notes", "notes-folder", "Notes Folder", ["markdown", "files", "location", "sync"]),
  entry("notes", "notes-in-root", "Notes in Root Search", ["search notes", "find"]),
  entry("focus", "focus-minutes", "Default Session Length", ["duration", "minutes", "pomodoro"]),
  entry("focus", "focus-preset", "Default Preset", ["block list", "allow list"]),
  entry("focus", "focus-blocked-apps", "Blocked Apps", ["minimize", "quit", "warn", "distraction"]),
  entry("focus", "focus-dnd", "Do Not Disturb", ["notifications", "quiet", "silence"]),
  entry("focus", "focus-bar", "Focus Bar", ["floating", "timer", "overlay"]),
  entry("focus", "focus-presets", "Presets", ["categories", "block", "allow", "sites", "apps"]),
  entry("snippets", "snippets-list", "Your Snippets", [
    "text expansion",
    "keywords",
    "new snippet",
    "edit snippet",
    "snippets.toml",
  ]),
  entry("quicklinks", "quicklinks-list", "Your Quicklinks", [
    "links",
    "urls",
    "bookmarks",
    "new quicklink",
    "edit quicklink",
    "quicklinks.toml",
  ]),
  entry("scripts", "script-folders", "Script Folders", ["scripts", "directories", "commands"]),
  entry("scripts", "automations", "Automations", [
    "shortcuts",
    "workflows",
    "automate",
    "scripts",
    "root search",
  ]),
  entry("workflows", "workflows-list", "Workflows", [
    "automation",
    "trigger",
    "schedule",
    "cron",
    "hotkey",
    "clipboard",
    "file watch",
    "steps",
    "pipeline",
  ]),
  entry("ai", "ai-models", "Models", ["ai", "download", "llm", "gguf", "offline", "delete"]),
  entry("ai", "ai-model", "Model", ["ai", "default", "llm", "assistant"]),
  entry("ai", "translate-to", "Translate To", ["ai", "translate", "translation", "language"]),
  entry("ai", "ai-presets", "Presets", ["ai", "preset", "assistant", "persona", "instructions"]),
  entry("ai", "ai-providers", "Providers", [
    "ai",
    "provider",
    "api key",
    "openai",
    "anthropic",
    "ollama",
    "lm studio",
    "external",
  ]),
  entry("ai", "ai-provider-chat", "Answer With", [
    "ai",
    "provider",
    "feature",
    "on-device",
    "chat",
    "quick ai",
    "translate",
  ]),
  entry("ai", "ai-tools", "Tools", ["ai", "tools", "function calling", "permissions", "allow"]),
  entry("ai", "mcp-servers", "MCP Servers", ["ai", "mcp", "model context protocol", "tools"]),
  entry("ai", "mcp-local-server", "Spellbar as an MCP Server", [
    "ai",
    "mcp",
    "agents",
    "server",
    "token",
  ]),
  entry("ai", "context-length", "Context Length", ["ai", "tokens", "window", "memory"]),
  entry("ai", "download-model", "Download the Recommended Model", [
    "ai",
    "model",
    "llm",
    "assistant",
    "offline",
  ]),
  entry("ai", "ai-gpu", "Use the GPU", ["ai", "metal", "vulkan", "graphics", "acceleration"]),
  entry("ai", "ai-threads", "CPU Threads", ["ai", "cores", "performance"]),
  entry("ai", "ai-memory", "Memory Limit", ["ai", "ram", "memory"]),
  entry("ai", "ai-idle", "Unload After", ["ai", "idle", "memory", "unload"]),
  entry("ai", "keep-chats", "Keep Chat History", ["ai", "chat", "history", "privacy"]),
  entry("ai", "clear-chats", "Chat History", ["ai", "chat", "delete", "clear"]),
  entry("ai", "ai-commands", "AI Commands", ["ai", "prompts", "templates", "custom", "writing"]),
  entry("extensions", "extensions", "Extensions", [
    "plugins",
    "permissions",
    "capabilities",
    "preferences",
    "api token",
  ]),
  entry("store", "store", "Store", [
    "marketplace",
    "install",
    "plugins",
    "extensions",
    "update",
    "uninstall",
    "browse",
  ]),
  entry("privacy", "privacy-audit", "Audit Log", [
    "privacy",
    "dashboard",
    "log",
    "requests",
    "network",
    "export",
    "plugins",
  ]),
  entry("privacy", "privacy-store-clipboard", "Clear Clipboard History", ["privacy", "data"]),
  entry("privacy", "privacy-store-searchHistory", "Clear Search History", [
    "privacy",
    "data",
    "history",
  ]),
  entry("sync", "sync-folder", "Configuration Folder", [
    "move",
    "location",
    "synced folder",
    "cloud",
    "path",
  ]),
  entry("sync", "sync-files", "Files That Sync", ["sync", "local", "secret", "excluded"]),
  entry("sync", "sync-git", "Git Sync", [
    "git",
    "repository",
    "push",
    "pull",
    "remote",
    "token",
    "ssh",
  ]),
  entry("sync", "sync-conflicts", "Sync Conflicts", ["merge", "conflicted copy", "resolve"]),
  entry("sync", "sync-machine", "This Computer", [
    "per machine",
    "override",
    "pin",
    "local settings",
    "host",
  ]),
  entry("sync", "sync-archive", "Import and Export Settings", [
    "export",
    "import",
    "archive",
    "transfer",
    "migrate",
  ]),
  entry("sync", "backups", "Automatic Backups", [
    "backup",
    "snapshot",
    "restore",
    "retention",
    "history",
  ]),
  entry("advanced", "config-folder", "Configuration Folder", ["toml", "sync", "files", "path"]),
  entry("advanced", "log-level", "Log Level", ["logs", "debug", "trace", "verbose"]),
  entry("advanced", "reset-ranking", "Reset Ranking", [
    "frecency",
    "learned",
    "history",
    "results order",
  ]),
  entry("advanced", "run-setup", "Run Setup Again", [
    "onboarding",
    "welcome",
    "first run",
    "permissions",
    "wizard",
  ]),
  entry("about", "version", "Version", ["about", "update", "licenses"]),
  entry("about", "updates", "Software Update", ["update", "upgrade", "new version", "release"]),
  entry("about", "check-for-updates", "Check for Updates Automatically", [
    "update",
    "automatic",
    "background",
  ]),
];

/** Lower case without accents, for matching. */
function fold(text: string): string {
  return text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();
}

/** The anchor of a plugin in Settings › Extensions, which search opens. */
export const pluginAnchor = (id: string) => `plugin-${id}`;

/** A loaded plugin as search finds it: by its name, ID and commands. */
export function pluginEntry(plugin: {
  id: string;
  name: string;
  commands: readonly { title: string }[];
}): SettingEntry {
  return entry("extensions", pluginAnchor(plugin.id), plugin.name, [
    plugin.id,
    ...plugin.commands.map((command) => command.title),
  ]);
}

/** The pages themselves, found by their titles ahead of the settings on them. */
const PAGE_ENTRIES: readonly SettingEntry[] = PAGES.map((page) => entry(page.id, "", page.title));

/** Whether a search result is a page rather than a setting on one. */
export const isPageEntry = (found: SettingEntry) => found.id === "";

/**
 * The settings `query` finds: every word of the query must start a word of the setting's
 * label, its keywords or its page title. Labels that start with the query come first, and
 * a page whose title does comes before the settings on it. `extra` (such as the loaded
 * plugins) is searched after the built-in settings.
 */
export function searchSettings(query: string, extra: readonly SettingEntry[] = []): SettingEntry[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const scored: { entry: SettingEntry; score: number; index: number }[] = [];
  [...PAGE_ENTRIES, ...SETTINGS, ...extra].forEach((setting, index) => {
    const label = fold(setting.label);
    const haystack = [label, ...setting.keywords.map(fold), fold(pageTitle(setting.page))];
    const starts = haystack.flatMap((text) => text.split(/[^\p{L}\p{N}]+/u).filter(Boolean));
    const phrases = haystack;
    const matches = words.every(
      (word) =>
        starts.some((start) => start.startsWith(word)) ||
        phrases.some((phrase) => phrase.startsWith(word)),
    );
    if (!matches) return;
    const score = label.startsWith(words.join(" ")) ? 0 : label.includes(words[0] ?? "") ? 1 : 2;
    scored.push({ entry: setting, score, index });
  });
  return scored
    .sort((a, b) => a.score - b.score || a.index - b.index)
    .map(({ entry: found }) => found);
}
