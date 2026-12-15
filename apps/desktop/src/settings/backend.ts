import type { Platform } from "@spellbar/ui";
import { deferUnlisten, type Unlisten } from "../ipc/backend";
import { commands, events } from "../ipc/bindings.gen";
import type {
  AiCommandFields,
  AiCommandRow,
  AiState,
  AppChoice,
  AppInfo,
  AuditQuery,
  AuditRow,
  BackupInfo,
  BrowserSource,
  CapabilityDecision,
  ClipboardStatus,
  CommandGroup,
  ConfigFile,
  ConflictDecision,
  DataStoreKind,
  DeveloperTools,
  ExtensionSettings,
  FallbackList,
  FileChange,
  FileIndexStatus,
  FocusPreset,
  FocusPresets,
  FormErrors,
  FormValues,
  HotkeyMode,
  HotkeySupport,
  HyperKeyStatus,
  Icon,
  ImportPreview,
  InstalledPlugin,
  InstalledThemeInfo,
  ItemKey,
  LaunchForm,
  LibrarySave,
  LibrarySummary,
  LocalItem,
  LocalServerFields,
  LocalSettings,
  McpServerConfig,
  McpState,
  ModelProgress,
  MoveChoice,
  MovePreview,
  OpenMode,
  PackExport,
  PackExported,
  PackPreview,
  PermissionKind,
  PermissionStatus,
  PimKind,
  PimStatus,
  PresetFields,
  PresetsState,
  PrivacyOverview,
  ProviderFields,
  ProvidersState,
  QuickKeyRow,
  QuicklinkInput,
  QuicklinksDocument,
  RemovalPlan,
  RunRecord,
  SettingChange,
  SettingsState,
  SnippetInput,
  SnippetsDocument,
  StoreCatalogue,
  StoreDetail,
  StoreMarketplace,
  StorePlan,
  StoreTarget,
  StoreThemeDetail,
  Submission,
  SubmissionWritten,
  SyncOutcome,
  SyncState,
  ThemeFileState,
  ToolInfo,
  ToolPolicy,
  UpdateState,
  WindowCommandFields,
  WindowLayoutFields,
  WindowLayouts,
  WorkflowDocument,
  WorkflowProblem,
  WorkflowSpec,
  WorkflowsList,
  WorkflowsMeta,
  WorkflowTarget,
  WorkflowTestEvent,
} from "./types";

/**
 * Everything the settings window asks of the main process. Changes go to the files in the
 * config folder; the window learns about changes (its own and hand edits) from
 * `onSettingsChanged` and `onCommandsChanged`. Methods that change something reject with a
 * `CommandError` whose message is for the user.
 */
export interface SettingsBackend {
  state(): Promise<SettingsState>;
  update(change: SettingChange): Promise<SettingsState>;
  /** How global hotkeys reach Spellbar here (the desktop portal on Wayland, BAR-1). */
  hotkeySupport(): Promise<HotkeySupport>;
  /** Opens the desktop's settings for Spellbar's shortcuts (Wayland). */
  configureDesktopHotkeys(): Promise<void>;
  /** Removes this system's override of a setting (`bar.hotkey`) in `settings.toml`. */
  removeOverride(key: string): Promise<SettingsState>;
  commandList(): Promise<CommandGroup[]>;
  setAlias(itemId: string, alias: string | null): Promise<void>;
  setHotkey(itemId: string, hotkey: string | null, mode: HotkeyMode): Promise<void>;
  setEnabled(itemId: string, enabled: boolean): Promise<void>;
  /** Saves how an application starts: Open's preset and its named presets (APP-2). */
  setLaunch(itemId: string, launch: LaunchForm): Promise<void>;
  /** Short aliases worth giving commands the user often finds by typing (BAR-16). */
  quickKeySuggestions(): Promise<QuickKeyRow[]>;
  /** Stops suggesting a quick key for this command, until ranking is reset. */
  dismissQuickKey(itemId: string): Promise<void>;
  fallbackList(): Promise<FallbackList>;
  clipboardStatus(): Promise<ClipboardStatus>;
  /** Deletes the clipboard history; returns how many clips went. */
  clearClipboard(keepPinned: boolean): Promise<number>;
  installedApps(): Promise<AppChoice[]>;
  fileIndexStatus(): Promise<FileIndexStatus>;
  /** The browser profiles bookmarks were read from. */
  browserSources(): Promise<BrowserSource[]>;
  /** The browsers Spellbar reads on this system, by name, installed or not. */
  readableBrowsers(): Promise<string[]>;
  /** The editor and terminal developer commands use, and the usual project folders. */
  developerTools(): Promise<DeveloperTools>;
  /** Where contacts and calendars come from, and every calendar. */
  pimStatus(): Promise<PimStatus>;
  /** Asks for access to the system's contacts or calendars, then reads them again. */
  requestPimAccess(kind: PimKind): Promise<PimStatus>;
  rebuildFileIndex(): Promise<void>;
  /** Forgets what Spellbar's content index read and reads every file again. */
  rebuildContentIndex(): Promise<void>;
  ignoreRules(): Promise<string>;
  saveIgnoreRules(rules: string): Promise<void>;
  /** Asks for a folder with the system's dialog; `null` when cancelled. */
  pickFolder(title: string): Promise<string | null>;
  /** The notes folder in use (NOTE-1). */
  notesFolder(): Promise<string>;
  /** Shows the notes folder in the file manager. */
  revealNotesFolder(): Promise<void>;
  /** The focus presets, the built-in categories and whether Do Not Disturb works (FOCUS-1). */
  focusPresets(): Promise<FocusPresets>;
  /** Adds a preset (empty `id`) or replaces one; resolves with it as saved. */
  saveFocusPreset(preset: FocusPreset): Promise<FocusPreset>;
  removeFocusPreset(id: string): Promise<void>;
  /** Custom window commands, layouts, the displays and the built-in positions (WIN-3). */
  windowLayouts(): Promise<WindowLayouts>;
  /** Adds a custom window command (empty `id`) or replaces one; resolves with it as saved. */
  saveWindowCommand(command: WindowCommandFields): Promise<WindowCommandFields>;
  removeWindowCommand(id: string): Promise<void>;
  /** Adds a layout (empty `id`) or replaces one; resolves with it as saved. */
  saveWindowLayout(layout: WindowLayoutFields): Promise<WindowLayoutFields>;
  removeWindowLayout(id: string): Promise<void>;
  /** The windows on the current desktop as an unsaved layout called `name`. */
  captureWindowLayout(name: string): Promise<WindowLayoutFields>;
  librarySummary(): Promise<LibrarySummary>;
  /** Puts text on the clipboard, such as the full path behind a `~/…` one. */
  copyText(text: string): Promise<void>;
  /** snippets.toml, its snippets and the placeholder help (SNIP-1). */
  snippetsDocument(): Promise<SnippetsDocument>;
  /** Adds a snippet (`id` is `null`) or changes one; resolves with what to fix instead. */
  saveSnippet(id: string | null, input: SnippetInput): Promise<LibrarySave>;
  deleteSnippet(id: string): Promise<void>;
  /** Saves snippets.toml as typed, when it can be read. */
  saveSnippetsSource(source: string): Promise<LibrarySave>;
  /** quicklinks.toml, its quicklinks and the apps they can open with (LINK-1). */
  quicklinksDocument(): Promise<QuicklinksDocument>;
  saveQuicklink(id: string | null, input: QuicklinkInput): Promise<LibrarySave>;
  deleteQuicklink(id: string): Promise<void>;
  saveQuicklinksSource(source: string): Promise<LibrarySave>;
  addScriptFolder(path: string): Promise<void>;
  removeScriptFolder(path: string): Promise<void>;
  openConfigFile(file: ConfigFile, mode: OpenMode): Promise<void>;
  resetAllRanking(): Promise<void>;
  /** Whether the hyper key works (BAR-14); starts it once a missing permission is granted. */
  hyperKeyStatus(): Promise<HyperKeyStatus>;
  /** Asks for a system permission: the system's prompt, then its settings page. */
  requestPermission(permission: PermissionKind): Promise<PermissionStatus>;
  appInfo(): Promise<AppInfo>;
  /** Where app updates stand. */
  updateState(): Promise<UpdateState>;
  /** Asks the release server for a newer version now; resolves with the new state. */
  checkForUpdates(): Promise<UpdateState>;
  /** Downloads and installs the version the last check found; `onUpdateChanged` follows. */
  installUpdate(): Promise<void>;
  /** Restarts the app into the installed update. */
  restartToUpdate(): Promise<void>;
  onUpdateChanged(listener: (state: UpdateState) => void): Unlisten;
  /** The loaded plugins with their capabilities, preferences and commands. */
  extensionList(): Promise<ExtensionSettings[]>;
  /**
   * Saves the preferences of a plugin (`command` `null`) or of one of its commands; resolves
   * with the problems per field when values were not accepted.
   */
  saveExtensionPreferences(
    plugin: string,
    command: string | null,
    values: FormValues,
  ): Promise<FormErrors | null>;
  /** Allows, refuses or asks again about a capability a plugin declares. */
  setExtensionCapability(plugin: string, key: string, decision: CapabilityDecision): Promise<void>;
  /** Asks for files or folders with the system's dialog, for a file picker field. */
  pickFiles(title: string, multiple: boolean, directories: boolean): Promise<string[]>;
  /** The privacy dashboard: plugins, their capabilities, data and schedules, and the app's data. */
  privacyOverview(): Promise<PrivacyOverview>;
  /** A page of the audit log, newest first. */
  privacyAudit(query: AuditQuery, limit: number): Promise<AuditRow[]>;
  /** Saves the audit entries `query` accepts as JSON; how many, `null` when cancelled. */
  exportPrivacyAudit(query: AuditQuery): Promise<number | null>;
  /** Deletes a plugin's stored data and cache; its preferences and approvals stay. */
  clearPluginData(plugin: string): Promise<void>;
  /** Forgets the approvals of a plugin that is no longer loaded. */
  forgetPluginApprovals(plugin: string): Promise<void>;
  /** Turns a plugin off or back on. */
  setPluginEnabled(plugin: string, enabled: boolean): Promise<void>;
  /** Clears one kind of the app's own data; the file index is read again. */
  clearDataStore(kind: DataStoreKind): Promise<void>;
  /**
   * The marketplaces and their plugins. The first call fetches the official catalogue, and
   * `refresh` fetches it again.
   */
  storeCatalogue(refresh: boolean): Promise<StoreCatalogue>;
  /** A plugin's page: README, screenshots, capabilities and commands. */
  storeDetail(marketplace: string, id: string): Promise<StoreDetail>;
  /** Adds a marketplace by git URL, `owner/repo` or folder. */
  addMarketplace(source: string): Promise<StoreMarketplace>;
  /** Removes an added marketplace, uninstalling its plugins or keeping them. */
  removeMarketplace(name: string, uninstall: boolean): Promise<void>;
  /** Fetches a marketplace again, or all of them for `null`. */
  refreshMarketplace(name: string | null): Promise<StoreMarketplace[]>;
  /** Turns automatic updates (that ask for nothing new) of a marketplace on or off. */
  setMarketplaceAutoUpdate(name: string, on: boolean): Promise<void>;
  /** Downloads and checks a plugin; resolves with what installing it means. */
  prepareInstall(marketplace: string, id: string): Promise<StorePlan>;
  /** The same for a git URL, folder or `.spellbar` package. */
  prepareDirectInstall(source: string): Promise<StorePlan>;
  /** The same for the update of an installed plugin. */
  prepareUpdate(id: string): Promise<StorePlan>;
  /** The user said no to a prepared install. */
  cancelInstall(token: string): Promise<void>;
  /** The user agreed to a prepared install. */
  install(token: string): Promise<StorePlan>;
  /** Uninstalls a plugin; deletes what it stored when `clearData`. */
  uninstall(id: string, clearData: boolean): Promise<void>;
  /** The plugins the store installed. */
  installedPlugins(): Promise<InstalledPlugin[]>;
  /** Where a link asked the store to open, once. */
  takeStoreTarget(): Promise<StoreTarget | null>;
  /** Calls `listener` when a link asks the open store to show something. */
  onStoreTarget(listener: (target: StoreTarget) => void): Unlisten;
  /** Calls `listener` when marketplaces or installs changed in the background. */
  onStoreChanged(listener: () => void): Unlisten;
  /** A theme's store page: README, screenshots and its file for the preview (EXT-10). */
  storeThemeDetail(marketplace: string, id: string): Promise<StoreThemeDetail>;
  /** Installs a theme of a marketplace, or updates it to the listed version. */
  installTheme(marketplace: string, id: string): Promise<InstalledThemeInfo>;
  /** Uninstalls a theme; the default theme takes its place when it was in use. */
  uninstallTheme(id: string): Promise<void>;
  /** The themes the store installed. */
  installedThemes(): Promise<InstalledThemeInfo[]>;
  /** The theme files: the user's themes folder, then installed themes. */
  themeFiles(): Promise<ThemeFileState[]>;
  /** The file of theme `id` when it is not built in; `null` for built-in themes. */
  themeSource(id: string): Promise<string | null>;
  /** Saves a theme to the user's themes folder; `replaces` is the ID it was saved as before. */
  saveTheme(text: string, replaces: string | null): Promise<ThemeFileState>;
  /** Deletes a theme of the user's themes folder. */
  deleteTheme(id: string): Promise<void>;
  /** Asks for a theme file to import; its text, `null` when cancelled. */
  importTheme(): Promise<string | null>;
  /** Saves a theme file where the user picks; the path, `null` when cancelled. */
  exportTheme(text: string, fileName: string): Promise<string | null>;
  /**
   * Writes `themes/<id>/` for a marketplace pull request into `folder` (or one the user
   * picks, for `null`); `null` when cancelled.
   */
  prepareThemeSubmission(
    submission: Submission,
    folder: string | null,
  ): Promise<SubmissionWritten | null>;
  /** Picks a color from the screen; `#rrggbb`, `null` when cancelled. */
  pickScreenColor(): Promise<string | null>;
  /** Calls `listener` when theme files changed on disk, were saved, installed or removed. */
  onThemesChanged(listener: () => void): Unlisten;
  openUrl(url: string): Promise<void>;
  /** Opens the first-run setup again. */
  openOnboarding(): Promise<void>;
  onSettingsChanged(listener: (state: SettingsState) => void): Unlisten;
  onCommandsChanged(listener: () => void): Unlisten;
  /** Calls `listener` when the app asks the open window to show a page. */
  /** The main process asks for a page, and maybe a row of it (by its anchor) to scroll to. */
  onShowPage(listener: (page: string, row: string | null) => void): Unlisten;
  /** URL of an application or image icon, as the bar draws it; `null` for other icons. */
  iconUrl(icon: Icon, size: number): string | null;
  /** Settings › AI: the models and where each stands, the hardware, the user's AI commands. */
  aiState(): Promise<AiState>;
  /** Starts downloading a model; `onModelProgress` and `onAiChanged` follow. */
  downloadModel(id: string): Promise<void>;
  /** Stops a download; what was downloaded is kept for the next try. */
  cancelModelDownload(id: string): Promise<void>;
  deleteModel(id: string): Promise<void>;
  /** Fetches the model list from the project's repository. */
  refreshModels(): Promise<AiState>;
  /** Stops the AI runtime now, freeing the model's memory. */
  unloadModel(): Promise<void>;
  addAiCommand(fields: AiCommandFields): Promise<AiCommandRow>;
  updateAiCommand(id: string, fields: AiCommandFields): Promise<AiCommandRow>;
  removeAiCommand(id: string): Promise<void>;
  /** Changes how a tool's calls are approved; `null` goes back to its default. */
  setToolPolicy(key: string, policy: ToolPolicy | null): Promise<ToolInfo[]>;
  /** MCP servers and Spellbar's own server. */
  mcpState(): Promise<McpState>;
  /** Adds a server, or changes the one named `original`, and connects it. */
  saveMcpServer(original: string | null, server: McpServerConfig): Promise<McpState>;
  removeMcpServer(name: string): Promise<McpState>;
  setMcpServerEnabled(name: string, enabled: boolean): Promise<McpState>;
  reconnectMcpServer(name: string): Promise<McpState>;
  setLocalMcpServer(fields: LocalServerFields): Promise<McpState>;
  /** Approves a client (`true`), takes it back (`false`) or forgets it (`null`). */
  setMcpClient(name: string, approved: boolean | null): Promise<McpState>;
  copyMcpToken(): Promise<void>;
  /** External providers and which feature answers with which. */
  aiProviders(): Promise<ProvidersState>;
  /** Adds or changes a provider; `key` replaces its API key, an empty one deletes it. */
  saveAiProvider(provider: ProviderFields, key: string | null): Promise<ProvidersState>;
  removeAiProvider(id: string): Promise<ProvidersState>;
  /** Makes `feature` answer with provider `provider`, or the on-device model for `null`. */
  chooseAiProvider(feature: string, provider: string | null): Promise<ProvidersState>;
  /** The models a provider offers: checks its URL and key. */
  aiProviderModels(provider: ProviderFields, key: string | null): Promise<string[]>;
  /** The presets: named assistants for chat and the bar. */
  aiPresets(): Promise<PresetsState>;
  saveAiPreset(preset: PresetFields): Promise<PresetsState>;
  removeAiPreset(id: string): Promise<PresetsState>;
  /** Copies a preset to share to the clipboard; answers the text. */
  shareAiPreset(id: string): Promise<string>;
  /** Adds a shared preset from `text`, or from the clipboard for `null`. */
  importAiPreset(text: string | null): Promise<PresetsState>;
  /** Deletes every chat conversation. */
  clearChats(): Promise<void>;
  openChat(): Promise<void>;
  /** Calls `listener` when downloads, models, the runtime or the AI commands changed. */
  onAiChanged(listener: () => void): Unlisten;
  onModelProgress(listener: (id: string, progress: ModelProgress) => void): Unlisten;
  /** The config folder, which files sync, git sync, backups and packs (SET-4, SET-5, SET-11). */
  syncState(): Promise<SyncState>;
  /** Saves this computer's choices for git sync and backups. */
  saveSyncSettings(settings: LocalSettings): Promise<void>;
  /** What moving the config folder to `folder` would do. */
  previewMove(folder: string): Promise<MovePreview>;
  /** Moves the config folder to `folder` (after a backup) and restarts the app. */
  moveConfigFolder(folder: string, choice: MoveChoice): Promise<void>;
  /** Makes the config folder a git repository with this remote, keeps `token`, and syncs. */
  connectGit(url: string, branch: string, token: string | null): Promise<SyncOutcome>;
  /** Syncs now; `decisions` settle the conflicts the last sync found. */
  syncNow(decisions: ConflictDecision[] | null): Promise<SyncOutcome>;
  /** Keeps the HTTPS token for git sync in the credential store; `null` forgets it. */
  setGitToken(token: string | null): Promise<void>;
  /** Uses a copy a sync service left in place of its file (`useCopy`), or deletes it. */
  resolveConflictCopy(copy: string, useCopy: boolean): Promise<void>;
  /** Asks where to save exported settings; `null` when cancelled. */
  pickSettingsExport(): Promise<string | null>;
  /** Asks for a settings file to import; `null` when cancelled. */
  pickSettingsImport(): Promise<string | null>;
  /** Exports the synced files to `path`; resolves with how many. */
  exportSettings(path: string): Promise<number>;
  /** What importing the settings file at `path` would change. */
  previewImport(path: string): Promise<ImportPreview>;
  /** Imports `paths` of the settings file (all for `null`) after a backup; the files changed. */
  importSettings(path: string, paths: string[] | null): Promise<string[]>;
  /** Backs up the config folder now; `null` when nothing changed since the newest backup. */
  backupNow(): Promise<BackupInfo | null>;
  /** What restoring a backup would change. */
  previewBackup(id: string): Promise<FileChange[]>;
  /** Restores `paths` of a backup (all for `null`) after a backup; the files changed. */
  restoreBackup(id: string, paths: string[] | null): Promise<string[]>;
  deleteBackup(id: string): Promise<void>;
  /** Shows the backups folder in the file manager. */
  revealBackups(): Promise<void>;
  /** Keeps a table of settings.toml for this computer only, or shares it again. */
  pinSettingsTable(table: string, pinned: boolean): Promise<void>;
  /** Reads a pack (git URL, `owner/repo` or folder) and previews installing it. */
  previewPack(source: string): Promise<PackPreview>;
  /** Fetches an installed pack again and previews its update. */
  previewPackUpdate(name: string): Promise<PackPreview>;
  /** Installs a previewed pack; conflicting items are replaced only when in `replace`. */
  installPack(token: number, replace: ItemKey[], autoUpdate: boolean | null): Promise<void>;
  /** What removing a pack would remove, and which of its items the user changed. */
  packRemoval(name: string): Promise<RemovalPlan>;
  /** Removes a pack and its items; changed items too when `removeChanged`. */
  removePack(name: string, removeChanged: boolean): Promise<void>;
  setPackAutoUpdate(name: string, on: boolean): Promise<void>;
  /** Checks every pack for updates now. */
  checkPacks(): Promise<void>;
  /** The items of the config folder that can go into a pack. */
  packItems(): Promise<LocalItem[]>;
  /** Writes a pack into a folder, commits it and, when asked, publishes it. */
  exportPack(request: PackExport): Promise<PackExported>;
  /** Calls `listener` when sync, backups or packs changed. */
  onSyncChanged(listener: () => void): Unlisten;
  /** The workflows folder and its workflows (FLOW-1). */
  workflowsList(): Promise<WorkflowsList>;
  /** What the workflow editor offers: text operations and the `mod` key. */
  workflowsMeta(): Promise<WorkflowsMeta>;
  /** A workflow's file: its text, what it says and its problems. */
  workflow(id: string): Promise<WorkflowDocument>;
  /** The problems of a workflow as the editor holds it. */
  checkWorkflow(spec: WorkflowSpec): Promise<WorkflowProblem[]>;
  /** Saves the editor's workflow to its file; resolves with the file as read back. */
  saveWorkflow(id: string, spec: WorkflowSpec): Promise<WorkflowDocument>;
  /** Saves a workflow file's text as typed. */
  saveWorkflowSource(id: string, source: string): Promise<WorkflowDocument>;
  /** Makes a workflow with a keyword trigger and a first step. */
  createWorkflow(name: string): Promise<WorkflowDocument>;
  deleteWorkflow(id: string): Promise<void>;
  setWorkflowEnabled(id: string, enabled: boolean): Promise<void>;
  /** Stops every run of a workflow. */
  stopWorkflow(id: string): Promise<void>;
  /**
   * Test-runs what the editor holds, numbered `run`; `onWorkflowTest` reports each step.
   * Copy, paste, notify, open and show are only reported unless `perform` is set.
   */
  testWorkflow(
    run: number,
    id: string,
    spec: WorkflowSpec,
    input: string,
    args: string[],
    perform: boolean,
  ): Promise<void>;
  stopWorkflowTest(run: number): Promise<void>;
  /** The newest runs of a workflow, or of all of them for `null`. */
  workflowHistory(id: string | null, limit: number): Promise<RunRecord[]>;
  clearWorkflowHistory(id: string | null): Promise<void>;
  /** Shows a workflow's file, or the workflows folder for `null`, in the file manager. */
  revealWorkflow(id: string | null): Promise<void>;
  /** The workflow the bar asked the editor to show, once. */
  takeWorkflowTarget(): Promise<WorkflowTarget | null>;
  /** Calls `listener` when workflow files changed or a run started or ended. */
  onWorkflowsChanged(listener: () => void): Unlisten;
  /** Calls `listener` when the bar asks the open editor to show a workflow. */
  onShowWorkflow(listener: () => void): Unlisten;
  onWorkflowTest(listener: (event: WorkflowTestEvent) => void): Unlisten;
}

/** The real backend: typed commands and events from the main process. */
export function createTauriSettingsBackend(platform: Platform): SettingsBackend {
  const iconBase = platform === "windows" ? "http://icon.localhost" : "icon://localhost";
  const density = Math.max(1, Math.round(window.devicePixelRatio || 1));
  return {
    state: () => commands.settingsState(),
    update: (change) => commands.updateSetting(change),
    removeOverride: (key) => commands.removeSettingOverride(key),
    hotkeySupport: () => commands.hotkeySupport(),
    configureDesktopHotkeys: async () => {
      await commands.configureDesktopHotkeys();
    },
    commandList: () => commands.commandList(),
    setAlias: async (itemId, alias) => {
      await commands.setCommandAlias(itemId, alias);
    },
    setHotkey: async (itemId, hotkey, mode) => {
      await commands.setCommandHotkey(itemId, hotkey, mode);
    },
    setEnabled: async (itemId, enabled) => {
      await commands.setCommandEnabled(itemId, enabled);
    },
    setLaunch: async (itemId, launch) => {
      await commands.setCommandLaunch(itemId, launch);
    },
    quickKeySuggestions: () => commands.quickKeySuggestions(),
    dismissQuickKey: async (itemId) => {
      await commands.dismissQuickKey(itemId);
    },
    fallbackList: () => commands.fallbackList(),
    clipboardStatus: () => commands.clipboardStatus(),
    clearClipboard: (keepPinned) => commands.clearClipboardHistory(keepPinned),
    installedApps: () => commands.installedApps(),
    fileIndexStatus: () => commands.fileIndexStatus(),
    developerTools: () => commands.developerTools(),
    browserSources: () => commands.browserSources(),
    readableBrowsers: () => commands.readableBrowsers(),
    pimStatus: () => commands.pimStatus(),
    requestPimAccess: (kind) => commands.requestPimAccess(kind),
    rebuildFileIndex: async () => {
      await commands.rebuildFileIndex();
    },
    rebuildContentIndex: async () => {
      await commands.rebuildContentIndex();
    },
    ignoreRules: () => commands.fileIgnoreRules(),
    saveIgnoreRules: async (rules) => {
      await commands.saveFileIgnoreRules(rules);
    },
    pickFolder: (title) => commands.pickFolder(title),
    notesFolder: () => commands.notesFolder(),
    revealNotesFolder: async () => {
      await commands.notesReveal(null);
    },
    focusPresets: () => commands.focusPresets(),
    saveFocusPreset: (preset) => commands.focusSavePreset(preset),
    removeFocusPreset: async (id) => {
      await commands.focusRemovePreset(id);
    },
    windowLayouts: () => commands.windowLayouts(),
    saveWindowCommand: (command) => commands.windowSaveCommand(command),
    removeWindowCommand: async (id) => {
      await commands.windowRemoveCommand(id);
    },
    saveWindowLayout: (layout) => commands.windowSaveLayout(layout),
    removeWindowLayout: async (id) => {
      await commands.windowRemoveLayout(id);
    },
    captureWindowLayout: (name) => commands.windowCaptureLayout(name),
    librarySummary: () => commands.librarySummary(),
    copyText: async (text) => {
      await commands.copyText(text);
    },
    snippetsDocument: () => commands.snippetsDocument(),
    saveSnippet: (id, input) => commands.snippetsSave(id, input),
    deleteSnippet: async (id) => {
      await commands.snippetsDelete(id);
    },
    saveSnippetsSource: (source) => commands.snippetsSaveSource(source),
    quicklinksDocument: () => commands.quicklinksDocument(),
    saveQuicklink: (id, input) => commands.quicklinksSave(id, input),
    deleteQuicklink: async (id) => {
      await commands.quicklinksDelete(id);
    },
    saveQuicklinksSource: (source) => commands.quicklinksSaveSource(source),
    addScriptFolder: async (path) => {
      await commands.addScriptFolder(path);
    },
    removeScriptFolder: async (path) => {
      await commands.removeScriptFolder(path);
    },
    openConfigFile: async (file, mode) => {
      await commands.openConfigFile(file, mode);
    },
    resetAllRanking: async () => {
      await commands.resetAllRanking();
    },
    hyperKeyStatus: () => commands.hyperKeyStatus(),
    requestPermission: (permission) => commands.requestPermission(permission),
    appInfo: () => commands.appInfo(),
    updateState: () => commands.updateState(),
    checkForUpdates: () => commands.updateCheck(),
    installUpdate: async () => {
      await commands.updateInstall();
    },
    restartToUpdate: async () => {
      await commands.updateRestart();
    },
    onUpdateChanged: (listener) =>
      deferUnlisten(events.updateChanged.listen((event) => listener(event.payload.state))),
    extensionList: () => commands.extensionList(),
    saveExtensionPreferences: (plugin, command, values) =>
      commands.saveExtensionPreferences(plugin, command, values),
    setExtensionCapability: async (plugin, key, decision) => {
      await commands.setExtensionCapability(plugin, key, decision);
    },
    pickFiles: (title, multiple, directories) => commands.pickFiles(title, multiple, directories),
    privacyOverview: () => commands.privacyOverview(),
    privacyAudit: (query, limit) => commands.privacyAudit(query, limit),
    exportPrivacyAudit: (query) => commands.exportPrivacyAudit(query),
    clearPluginData: async (plugin) => {
      await commands.clearPluginData(plugin);
    },
    forgetPluginApprovals: async (plugin) => {
      await commands.forgetPluginApprovals(plugin);
    },
    setPluginEnabled: async (plugin, enabled) => {
      await commands.setPluginEnabled(plugin, enabled);
    },
    clearDataStore: async (kind) => {
      await commands.clearDataStore(kind);
    },
    storeCatalogue: (refresh) => commands.storeCatalogue(refresh),
    storeDetail: (marketplace, id) => commands.storeDetail(marketplace, id),
    addMarketplace: (source) => commands.storeAddMarketplace(source),
    removeMarketplace: async (name, uninstall) => {
      await commands.storeRemoveMarketplace(name, uninstall);
    },
    refreshMarketplace: (name) => commands.storeRefresh(name),
    setMarketplaceAutoUpdate: async (name, on) => {
      await commands.storeSetAutoUpdate(name, on);
    },
    prepareInstall: (marketplace, id) => commands.storePrepare(marketplace, id),
    prepareDirectInstall: (source) => commands.storePrepareDirect(source),
    prepareUpdate: (id) => commands.storePrepareUpdate(id),
    cancelInstall: async (token) => {
      await commands.storeCancel(token);
    },
    install: (token) => commands.storeInstall(token),
    uninstall: async (id, clearData) => {
      await commands.storeUninstall(id, clearData);
    },
    installedPlugins: () => commands.storeInstalled(),
    takeStoreTarget: () => commands.storeTakeTarget(),
    onStoreTarget: (listener) =>
      deferUnlisten(events.storeTargetChanged.listen((event) => listener(event.payload))),
    onStoreChanged: (listener) => deferUnlisten(events.storeChanged.listen(() => listener())),
    storeThemeDetail: (marketplace, id) => commands.storeThemeDetail(marketplace, id),
    installTheme: (marketplace, id) => commands.storeInstallTheme(marketplace, id),
    uninstallTheme: async (id) => {
      await commands.storeUninstallTheme(id);
    },
    installedThemes: () => commands.storeInstalledThemes(),
    themeFiles: () => commands.themesList(),
    themeSource: (id) => commands.themesSource(id),
    saveTheme: (text, replaces) => commands.themesSave(text, replaces),
    deleteTheme: async (id) => {
      await commands.themesDelete(id);
    },
    importTheme: () => commands.themesImport(),
    exportTheme: (text, fileName) => commands.themesExport(text, fileName),
    prepareThemeSubmission: (submission, folder) =>
      commands.themesPrepareSubmission(submission, folder),
    pickScreenColor: () => commands.themesPickColor(),
    onThemesChanged: (listener) => deferUnlisten(events.themesChanged.listen(() => listener())),
    openUrl: async (url) => {
      await commands.openUrl(url);
    },
    openOnboarding: async () => {
      await commands.openOnboarding();
    },
    onSettingsChanged: (listener) =>
      deferUnlisten(events.settingsChanged.listen((event) => listener(event.payload))),
    onCommandsChanged: (listener) => deferUnlisten(events.commandsChanged.listen(() => listener())),
    onShowPage: (listener) =>
      deferUnlisten(
        events.showSettingsPage.listen((event) =>
          listener(event.payload.page, event.payload.row ?? null),
        ),
      ),
    aiState: () => commands.aiState(),
    downloadModel: async (id) => {
      await commands.aiDownloadModel(id);
    },
    cancelModelDownload: async (id) => {
      await commands.aiCancelDownload(id);
    },
    deleteModel: async (id) => {
      await commands.aiDeleteModel(id);
    },
    refreshModels: () => commands.aiRefreshManifest(),
    unloadModel: async () => {
      await commands.aiUnload();
    },
    addAiCommand: (fields) => commands.aiAddCommand(fields),
    updateAiCommand: (id, fields) => commands.aiUpdateCommand(id, fields),
    removeAiCommand: async (id) => {
      await commands.aiRemoveCommand(id);
    },
    setToolPolicy: (key, policy) => commands.aiSetToolPolicy(key, policy),
    mcpState: () => commands.mcpState(),
    saveMcpServer: (original, server) => commands.mcpSaveServer(original, server),
    removeMcpServer: (name) => commands.mcpRemoveServer(name),
    setMcpServerEnabled: (name, enabled) => commands.mcpSetServerEnabled(name, enabled),
    reconnectMcpServer: (name) => commands.mcpReconnect(name),
    setLocalMcpServer: (fields) => commands.mcpSetLocalServer(fields),
    setMcpClient: (name, approved) => commands.mcpSetClient(name, approved),
    copyMcpToken: async () => {
      await commands.mcpCopyToken();
    },
    aiProviders: () => commands.aiProviders(),
    saveAiProvider: (provider, key) => commands.aiSaveProvider(provider, key),
    removeAiProvider: (id) => commands.aiRemoveProvider(id),
    chooseAiProvider: (feature, provider) => commands.aiChooseProvider(feature, provider),
    aiProviderModels: (provider, key) => commands.aiProviderModels(provider, key),
    aiPresets: () => commands.aiPresets(),
    saveAiPreset: (preset) => commands.aiSavePreset(preset),
    removeAiPreset: (id) => commands.aiRemovePreset(id),
    shareAiPreset: (id) => commands.aiSharePreset(id),
    importAiPreset: (text) => commands.aiImportPreset(text),
    clearChats: async () => {
      await commands.chatClearAll();
    },
    openChat: async () => {
      await commands.openChat();
    },
    syncState: () => commands.syncState(),
    saveSyncSettings: async (settings) => {
      await commands.syncSetSettings(settings);
    },
    previewMove: (folder) => commands.syncMovePreview(folder),
    moveConfigFolder: async (folder, choice) => {
      await commands.syncMove(folder, choice);
    },
    connectGit: (url, branch, token) => commands.syncGitConnect(url, branch, token),
    syncNow: (decisions) => commands.syncGitNow(decisions),
    setGitToken: async (token) => {
      await commands.syncGitSetToken(token);
    },
    resolveConflictCopy: async (copy, useCopy) => {
      await commands.syncResolveCopy(copy, useCopy);
    },
    pickSettingsExport: () => commands.syncPickExport(),
    pickSettingsImport: () => commands.syncPickImport(),
    exportSettings: (path) => commands.syncExport(path),
    previewImport: (path) => commands.syncImportPreview(path),
    importSettings: (path, paths) => commands.syncImport(path, paths),
    backupNow: () => commands.backupNow(),
    previewBackup: (id) => commands.backupPreview(id),
    restoreBackup: (id, paths) => commands.backupRestore(id, paths),
    deleteBackup: async (id) => {
      await commands.backupDelete(id);
    },
    revealBackups: async () => {
      await commands.backupReveal();
    },
    pinSettingsTable: async (table, pinned) => {
      await commands.settingsPinTable(table, pinned);
    },
    previewPack: (source) => commands.packPreview(source),
    previewPackUpdate: (name) => commands.packUpdatePreview(name),
    installPack: async (token, replace, autoUpdate) => {
      await commands.packInstall(token, replace, autoUpdate);
    },
    packRemoval: (name) => commands.packRemoval(name),
    removePack: async (name, removeChanged) => {
      await commands.packRemove(name, removeChanged);
    },
    setPackAutoUpdate: async (name, on) => {
      await commands.packSetAutoUpdate(name, on);
    },
    checkPacks: async () => {
      await commands.packCheck();
    },
    packItems: () => commands.packLocalItems(),
    exportPack: (request) => commands.packExport(request),
    onSyncChanged: (listener) => deferUnlisten(events.syncChanged.listen(() => listener())),
    workflowsList: () => commands.workflowsList(),
    workflowsMeta: () => commands.workflowsMeta(),
    workflow: (id) => commands.workflowsGet(id),
    checkWorkflow: (spec) => commands.workflowsCheck(spec),
    saveWorkflow: (id, spec) => commands.workflowsSave(id, spec),
    saveWorkflowSource: (id, source) => commands.workflowsSaveSource(id, source),
    createWorkflow: (name) => commands.workflowsCreate(name),
    deleteWorkflow: async (id) => {
      await commands.workflowsDelete(id);
    },
    setWorkflowEnabled: async (id, enabled) => {
      await commands.workflowsSetEnabled(id, enabled);
    },
    stopWorkflow: async (id) => {
      await commands.workflowsStop(id);
    },
    testWorkflow: async (run, id, spec, input, args, perform) => {
      await commands.workflowsTest(run, id, spec, input, args, perform);
    },
    stopWorkflowTest: async (run) => {
      await commands.workflowsStopTest(run);
    },
    workflowHistory: (id, limit) => commands.workflowsHistory(id, limit),
    clearWorkflowHistory: async (id) => {
      await commands.workflowsClearHistory(id);
    },
    revealWorkflow: async (id) => {
      await commands.workflowsReveal(id);
    },
    takeWorkflowTarget: () => commands.workflowsTakeTarget(),
    onWorkflowsChanged: (listener) =>
      deferUnlisten(events.workflowsChanged.listen(() => listener())),
    onShowWorkflow: (listener) => deferUnlisten(events.showWorkflow.listen(() => listener())),
    onWorkflowTest: (listener) =>
      deferUnlisten(events.workflowTestEvent.listen((event) => listener(event.payload))),
    onAiChanged: (listener) => deferUnlisten(events.aiChanged.listen(() => listener())),
    onModelProgress: (listener) =>
      deferUnlisten(
        events.aiDownloadProgress.listen((event) =>
          listener(event.payload.id, event.payload.progress),
        ),
      ),
    iconUrl: (icon, size) => {
      const query = `?size=${size * density}`;
      if (icon.type === "app") return `${iconBase}/app/${encodeURIComponent(icon.appId)}${query}`;
      if (icon.type === "image")
        return `${iconBase}/image/${encodeURIComponent(icon.path)}${query}`;
      return null;
    },
  };
}
