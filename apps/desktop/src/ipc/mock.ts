import { COPY_DEEP_LINK } from "../bar/model";
import { type BarPreferences, DEFAULT_BAR_PREFERENCES } from "../env";
import type { Backend } from "./backend";
import { isHexColor, isMediaPath } from "./media";
import { type MockCommand, type MockScripts, type MockView, mockCommands } from "./mockCommands";
import { customizeAction, customized, type MockCustomizations } from "./mockCustomize";
import { type MockWidgetLayout, mockWidgets } from "./mockWidgets";
import type {
  ActionOutcome,
  Alert,
  BarShown,
  DesktopWidgetState,
  DockState,
  Icon,
  Item,
  PendingConfirmation,
  PickerFrame,
  PickerPoint,
  PluginQuestion,
  RunAction,
  ScopeInfo,
  ScoredItem,
  SearchResponse,
  Section,
  ToastMessage,
  View,
  ViewHandle,
  ViewId,
  ViewsClosed,
  WidgetPlacement,
} from "./types";

/** The scopes of the mock (BAR-17): apps and commands search root, emoji and clipboard open views. */
const SCOPES: ScopeInfo[] = [
  {
    id: "apps",
    title: "Applications",
    keywords: ["a"],
    icon: { type: "glyph", name: "app" },
    command: null,
    placeholder: "Search applications…",
  },
  {
    id: "clipboard",
    title: "Clipboard History",
    keywords: ["c"],
    icon: { type: "glyph", name: "clipboard" },
    command: "clipboard:history",
    placeholder: "Search clipboard history…",
  },
  {
    id: "emoji",
    title: "Emoji & Symbols",
    keywords: ["e"],
    icon: { type: "glyph", name: "smile" },
    command: "spellbar:emoji",
    placeholder: "Search emoji and symbols…",
  },
  {
    id: "commands",
    title: "Commands",
    keywords: ["cmd"],
    icon: { type: "glyph", name: "command" },
    command: null,
    placeholder: null,
  },
];

/** The scope a query starts with: a keyword and a space, like the engine reads it. */
function parseScope(query: string): { scope: ScopeInfo; rest: string } | null {
  const text = query.trimStart();
  for (const scope of SCOPES) {
    for (const keyword of scope.keywords) {
      const head = text.slice(0, keyword.length);
      const after = text.slice(keyword.length);
      if (head.toLowerCase() === keyword && /^\s/.test(after))
        return { scope, rest: after.trimStart() };
    }
  }
  return null;
}

/**
 * An in-memory backend for developing the UI in a browser, for tests and for screenshots.
 * It mimics the main process closely enough to exercise every UI state; ranking is a simple
 * approximation of the real engine.
 */

interface MockApp {
  name: string;
  subtitle: string;
  keywords?: string[];
  colors: [string, string];
}

const APPS: MockApp[] = [
  {
    name: "Terminal",
    subtitle: "Utilities",
    keywords: ["shell", "console"],
    colors: ["#2d2d34", "#111114"],
  },
  {
    name: "Text Editor",
    subtitle: "Accessories",
    keywords: ["notepad"],
    colors: ["#60a5fa", "#2563eb"],
  },
  { name: "Calendar", subtitle: "Productivity", colors: ["#fb7185", "#e11d48"] },
  { name: "Calculator", subtitle: "Utilities", colors: ["#fbbf24", "#d97706"] },
  {
    name: "Files",
    subtitle: "System",
    keywords: ["file manager", "explorer"],
    colors: ["#38bdf8", "#0284c7"],
  },
  {
    name: "Settings",
    subtitle: "System",
    keywords: ["preferences", "control panel"],
    colors: ["#a1a1aa", "#52525b"],
  },
  { name: "Music", subtitle: "Media", colors: ["#f472b6", "#db2777"] },
  {
    name: "Photos",
    subtitle: "Media",
    keywords: ["images", "gallery"],
    colors: ["#facc15", "#22c55e"],
  },
  { name: "Mail", subtitle: "Internet", keywords: ["email"], colors: ["#60a5fa", "#1d4ed8"] },
  {
    name: "Web Browser",
    subtitle: "Internet",
    keywords: ["internet", "www"],
    colors: ["#34d399", "#0ea5e9"],
  },
  { name: "Notes", subtitle: "Productivity", colors: ["#fde047", "#eab308"] },
  { name: "Maps", subtitle: "Travel", colors: ["#4ade80", "#16a34a"] },
  { name: "Weather", subtitle: "Utilities", colors: ["#7dd3fc", "#3b82f6"] },
  {
    name: "System Monitor",
    subtitle: "Utilities",
    keywords: ["task manager", "activity"],
    colors: ["#a3e635", "#4d7c0f"],
  },
  {
    name: "Code Editor",
    subtitle: "Development",
    keywords: ["ide", "programming"],
    colors: ["#818cf8", "#4338ca"],
  },
  {
    name: "Screenshot",
    subtitle: "Utilities",
    keywords: ["capture"],
    colors: ["#c084fc", "#7c3aed"],
  },
  {
    name: "Telegram Desktop",
    subtitle: "Internet",
    keywords: ["chat"],
    colors: ["#38bdf8", "#0369a1"],
  },
  { name: "Video Player", subtitle: "Media", keywords: ["movies"], colors: ["#fb923c", "#ea580c"] },
];

function appItem(app: MockApp): Item {
  const key = app.name.toLowerCase().replaceAll(" ", "-");
  return {
    id: `apps:${key}`,
    title: app.name,
    subtitle: app.subtitle,
    icon: { type: "app", appId: key },
    kind: "application",
    keywords: app.keywords ?? [],
    alias: null,
    hotkey: null,
    accessories: [],
    actions: [
      { id: "open", title: "Open Application", shortcut: "Enter", style: "regular" },
      { id: "reveal", title: "Show in File Manager", shortcut: "mod+shift+f", style: "regular" },
      { id: "copy-path", title: "Copy Path", shortcut: "mod+shift+c", style: "regular" },
    ],
    arguments: [],
  };
}

const ITEMS = APPS.map(appItem);
const COLORS = new Map(APPS.map((app) => [app.name.toLowerCase().replaceAll(" ", "-"), app]));

/** Case-insensitive subsequence match with word-start preference; returns score and ranges. */
function match(
  query: string,
  text: string,
): { score: number; ranges: { start: number; end: number }[] } | null {
  const q = query.toLowerCase();
  const chars = Array.from(text);
  const lower = chars.map((c) => c.toLowerCase());
  const ranges: { start: number; end: number }[] = [];
  let score = 0;
  let qi = 0;
  for (let i = 0; i < lower.length && qi < q.length; i++) {
    if (lower[i] !== q[qi]) continue;
    const wordStart = i === 0 || chars[i - 1] === " ";
    score += wordStart ? 10 : 4;
    const last = ranges.at(-1);
    if (last && last.end === i) {
      last.end = i + 1;
      score += 6;
    } else {
      ranges.push({ start: i, end: i + 1 });
    }
    qi++;
  }
  if (qi < q.length) return null;
  if (lower.join("").startsWith(q)) score += 30;
  return { score: score - chars.length * 0.2, ranges };
}

function scored(item: Item, score: number, ranges: { start: number; end: number }[]): ScoredItem {
  return {
    item,
    score,
    matchRanges: ranges,
    explanation: {
      alias: null,
      title: score,
      keywords: null,
      subtitle: null,
      frecency: null,
      usage: null,
      favorite: null,
      context: null,
      contextReason: null,
      matchedField: "title",
      aliasExact: false,
      titleExact: false,
      titlePrefix: false,
      titleWordPrefix: false,
      acronym: false,
      learnedSelections: null,
      totalSelections: null,
    },
  };
}

/** A tiny arithmetic evaluator for the mock calculator answer: + - * / ^ and parentheses. */
function evaluate(input: string): number | null {
  const tokens = input.match(/\d+(?:\.\d+)?|[-+*/^()]/g);
  if (!tokens || tokens.join("") !== input.replace(/\s+/g, "") || !/[-+*/^]/.test(input))
    return null;
  let i = 0;
  const peek = () => tokens[i];
  const expr = (): number => {
    let value = term();
    while (peek() === "+" || peek() === "-")
      value = tokens[i++] === "+" ? value + term() : value - term();
    return value;
  };
  const term = (): number => {
    let value = power();
    while (peek() === "*" || peek() === "/")
      value = tokens[i++] === "*" ? value * power() : value / power();
    return value;
  };
  const power = (): number => {
    const base = unary();
    if (peek() === "^") {
      i++;
      return base ** power();
    }
    return base;
  };
  const unary = (): number => {
    if (peek() === "-") {
      i++;
      return -unary();
    }
    if (peek() === "(") {
      i++;
      const value = expr();
      i++;
      return value;
    }
    return Number(tokens[i++]);
  };
  const value = expr();
  return i === tokens.length && Number.isFinite(value) ? value : null;
}

/** Adds "Copy Deep Link" to the results a link can run, like the main process does. */
function withLinkActions(response: SearchResponse): SearchResponse {
  return {
    scope: response.scope,
    sections: response.sections.map((section) =>
      section.kind === "answer"
        ? section
        : {
            ...section,
            items: section.items.map((result) => ({
              ...result,
              item: {
                ...result.item,
                actions: [
                  ...result.item.actions,
                  {
                    id: COPY_DEEP_LINK,
                    title: "Copy Deep Link",
                    shortcut: "mod+shift+.",
                    style: "regular",
                  },
                ],
              },
            })),
          },
    ),
  };
}

function answerSection(query: string): Section | null {
  const value = evaluate(query.trim());
  if (value === null) return null;
  const display = new Intl.NumberFormat("en-US", { maximumSignificantDigits: 12 }).format(value);
  const item: Item = {
    id: "calculator:answer",
    title: display,
    subtitle: query.trim(),
    icon: { type: "glyph", name: "calculator" },
    kind: "answer",
    keywords: [],
    alias: null,
    hotkey: null,
    accessories: [{ type: "tag", text: "Math" }],
    actions: [
      { id: "copy", title: "Copy Answer", shortcut: "Enter", style: "regular" },
      { id: "paste", title: "Paste Answer", shortcut: "mod+Enter", style: "regular" },
    ],
    arguments: [],
  };
  return { kind: "answer", title: "Calculator", items: [scored(item, 1000, [])] };
}

/** App icons as colored letter tiles; files have none, so they draw their glyph. */
/** The mock's screen capture: pixel (x, y) is rgb(x, y, 128), both modulo 256. */
function gradient(width: number, height: number): Uint8ClampedArray {
  const pixels = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const at = (y * width + x) * 4;
      pixels[at] = x % 256;
      pixels[at + 1] = y % 256;
      pixels[at + 2] = 128;
      pixels[at + 3] = 255;
    }
  }
  return pixels;
}

function iconDataUrl(icon: Icon, size: number): string | null {
  if (icon.type !== "app") return null;
  const appId = icon.appId;
  const app = COLORS.get(appId);
  const [from, to] = app?.colors ?? ["#a1a1aa", "#52525b"];
  const letter = (app?.name ?? appId).charAt(0).toUpperCase();
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs><rect x="4" y="4" width="56" height="56" rx="14" fill="url(#g)"/><text x="32" y="42" font-family="system-ui,sans-serif" font-size="28" font-weight="600" text-anchor="middle" fill="white">${letter}</text></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** Media of the mock views: color swatches and a stand-in for a copied screenshot. */
function mediaDataUrl(path: string): string | null {
  if (!isMediaPath(path)) return null;
  const [kind, value] = path.split("/");
  let svg: string;
  if (kind === "color" && value && isHexColor(`#${value}`)) {
    svg = `<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120"><rect width="240" height="120" rx="12" fill="#${value}"/></svg>`;
  } else if (kind === "clipboard") {
    svg = `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7c5cff"/><stop offset="1" stop-color="#22d3ee"/></linearGradient></defs><rect width="640" height="360" fill="url(#g)"/><rect x="40" y="40" width="560" height="44" rx="12" fill="white" fill-opacity="0.85"/><rect x="40" y="104" width="560" height="216" rx="12" fill="white" fill-opacity="0.35"/></svg>`;
  } else {
    return null;
  }
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** Scores `item` for `query`: its alias typed exactly first, then title, then keywords. */
function matchItem(query: string, item: Item): ScoredItem | null {
  if (item.alias && item.alias.toLowerCase() === query.trim().toLowerCase())
    return scored(item, 1000, []);
  const result =
    match(query, item.title) ??
    (item.keywords.some((k) => match(query, k)) ? { score: 1, ranges: [] } : null);
  return result ? scored(item, result.score, result.ranges) : null;
}

function byScore(a: ScoredItem, b: ScoredItem): number {
  return (b.score ?? 0) - (a.score ?? 0);
}

function notFound(id: string | number): never {
  throw { kind: "notFound", message: `No item with ID ${id}` };
}

export interface MockOptions {
  /** Artificial latency per command, to exercise loading states. */
  latencyMs?: number;
  /** Item IDs pinned to the empty state, in order. */
  favorites?: string[];
  /** The bar's widget row (EXT-5). */
  widgets?: WidgetPlacement[];
  /** Desktop widgets and the dock. */
  widgetLayout?: Omit<MockWidgetLayout, "row">;
  /** The bar's preferences from the settings file. */
  bar?: Partial<BarPreferences>;
  /** Searches the user ran before, newest first (BAR-12). */
  history?: string[];
}

/** Creates the in-memory backend. */
export function createMockBackend({
  latencyMs = 0,
  favorites = [],
  widgets: initialWidgets = [],
  widgetLayout = {},
  bar: initialBar = {},
  history: initialHistory = [],
}: MockOptions = {}): Backend & {
  /** Every request to expand (`true`) or collapse the bar in compact mode, in order. */
  expansions(): { expanded: boolean; animate: boolean }[];
  /** Simulates a change of the bar's preferences in the settings file. */
  setBarPreferences(preferences: Partial<BarPreferences>): void;
  /** Number of views the UI has open, to check that it closes them. */
  openViews(): number;
  /** The pages the settings window was opened at, in order (`null`: its last page). */
  settingsOpened(): (string | null)[];
  /**
   * Simulates the main process showing the bar (as the hotkey would); with `reset`, after
   * it was hidden longer than the pop-to-root delay.
   */
  show(options?: { reset?: boolean }): void;
  /**
   * Simulates the main process showing the bar with a view it opened, as a typed snippet
   * keyword with arguments does.
   */
  present(view: MockView, icon: Icon): void;
  /**
   * Simulates the main process showing the bar with a root search, as a link, the command
   * line or an item hotkey whose command needs input does; `item` shows one item alone with
   * its argument values and question.
   */
  presentSearch(
    query: string,
    item?: { id: string; arguments?: string[]; focus?: number; confirmation?: PendingConfirmation },
  ): void;
  /** Simulates the main process sending a HUD message, marked as a failure if `failed`. */
  hud(message: string, failed?: boolean): void;
  /**
   * Simulates the main process starting a color pick over a capture of `width` × `height`
   * pixels: a gradient whose pixel (x, y) is rgb(x, y, 128) (both modulo 256).
   */
  startPicker(width: number, height: number): void;
  /** How the color picks ended: the point picked, or `null` when cancelled. */
  pickerAnswers(): { generation: number; point: PickerPoint | null }[];
  /**
   * Simulates the main process showing an alert in place of a notification the system
   * cannot show, such as a timer that ended; returns its ID.
   */
  alert(title: string, body: string, action?: string): number;
  /** What the user did with the alerts, in order: dismissed or performed, by ID. */
  alertAnswers(): { id: number; performed: boolean }[];
  /**
   * Lets the mock's scripts make progress: the running script prints a line (or finishes
   * with `finish`) and the inline script prints `inline`, and the bar is told as the main
   * process would.
   */
  advanceScripts(step: { line?: string; finish?: boolean; inline?: string }): void;
  /**
   * Simulates a plugin asking the user something in the bar; resolves with the ID of the
   * picked choice, or `null` when it was dismissed.
   */
  ask(question: Omit<PluginQuestion, "id">): Promise<string | null>;
  /** Simulates an open view showing a toast (or hiding it) after its action returned. */
  toast(viewId: ViewId, toast: ToastMessage | null): void;
  /** The selections the bar reported, in order. */
  selections(): { viewId: ViewId; itemId: string | null }[];
  /** Simulates a plugin reload that closes open views, as `spellbar-plugin dev` causes. */
  closeViews(closed: ViewsClosed): void;
  /** Simulates the "Customize Widgets" command. */
  customizeWidgets(): void;
  /** The widget row as the main process saved it. */
  savedRow(): WidgetPlacement[];
  /** The widget actions the UI ran, in order. */
  widgetActions(): { instance: string; row: string; action: string }[];
  /** The calls canvas frames made, in order. */
  canvasCalls(): { instance: string; method: string; params: unknown }[];
  /** The desktop widgets the UI started to drag, in order. */
  drags(): string[];
  /** The desktop widgets and the dock as the main process would keep them. */
  savedLayout(): { desktop: DesktopWidgetState[]; dock: DockState & { enabled: boolean } };
} {
  const widgets = mockWidgets({ ...widgetLayout, row: initialWidgets });
  const shown = new Set<(shown: BarShown) => void>();
  const hidden = new Set<() => void>();
  const hudListeners = new Set<(message: string, failed: boolean) => void>();
  const pickerListeners = new Set<(frame: PickerFrame) => void>();
  const pickerAnswers: { generation: number; point: PickerPoint | null }[] = [];
  let picker: PickerFrame | null = null;
  const alertListeners = new Set<(alerts: Alert[]) => void>();
  const alertAnswers: { id: number; performed: boolean }[] = [];
  let alerts: Alert[] = [];
  let lastAlertId = 0;
  const answerAlert = (id: number, performed: boolean) => {
    if (!alerts.some((alert) => alert.id === id)) return;
    alerts = alerts.filter((alert) => alert.id !== id);
    alertAnswers.push({ id, performed });
    for (const listener of alertListeners) listener(alerts);
  };
  const viewListeners = new Set<(viewId: number) => void>();
  const toastListeners = new Set<(viewId: ViewId, toast: ToastMessage | null) => void>();
  const selections: { viewId: ViewId; itemId: string | null }[] = [];
  const closedListeners = new Set<(closed: ViewsClosed) => void>();
  const resultListeners = new Set<() => void>();
  const questionListeners = new Set<(question: PluginQuestion) => void>();
  const questions = new Map<number, (choice: string | null) => void>();
  let lastQuestionId = 0;
  const settingsOpened: (string | null)[] = [];
  const expansions: { expanded: boolean; animate: boolean }[] = [];
  let barPreferences: BarPreferences = { ...DEFAULT_BAR_PREFERENCES, ...initialBar };
  const barListeners = new Set<(preferences: BarPreferences) => void>();
  let history = [...initialHistory];
  const recent: string[] = [];
  const scripts: MockScripts = { output: [], running: false, inline: "Sunny, 21°" };
  const commands: MockCommand[] = mockCommands(scripts);
  const views = new Map<number, MockView & { query: string }>();
  let nextViewId = 1;
  let visible = false;
  let presented: BarShown = { view: null, search: null, reset: false };
  const settings: MockCustomizations = {
    favorites: [...favorites],
    aliases: new Map(),
    hotkeys: new Map(),
  };
  /** Every item by ID, as root search shows it. */
  const findItem = (id: string): Item | undefined => {
    const item =
      ITEMS.find((candidate) => candidate.id === id) ??
      commands.find((command) => command.item.id === id)?.item;
    return item && customized(item, settings);
  };
  const resultsChanged = () => {
    for (const listener of resultListeners) listener();
  };
  const hideWindow = () => {
    visible = false;
    presented = { view: null, search: null, reset: false };
    for (const listener of hidden) listener();
  };
  const delay = () => new Promise((resolve) => setTimeout(resolve, latencyMs));

  const openView = (view: MockView): ViewHandle => {
    const id = nextViewId++;
    const query = view.initialQuery ?? "";
    views.set(id, { ...view, query });
    return { id, title: view.title, view: view.render(query), query };
  };
  const viewOf = (id: number) => views.get(id) ?? notFound(id);
  /** Carries out what the main process would: hide the window, confirm copies. */
  const carryOut = (outcome: ActionOutcome): ActionOutcome => {
    if (outcome.type === "close" || outcome.type === "pasteText") hideWindow();
    if (outcome.type === "hud") {
      hideWindow();
      for (const listener of hudListeners) listener(outcome.message, false);
    }
    if (outcome.type === "copyText") {
      hideWindow();
      for (const listener of hudListeners) listener("Copied to Clipboard", false);
    }
    return outcome;
  };
  const rememberedValues = new Map<string, string[]>();
  const remember = (itemId: string) => {
    const index = recent.indexOf(itemId);
    if (index !== -1) recent.splice(index, 1);
    recent.unshift(itemId);
  };

  const listen = <T>(set: Set<T>, listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };

  const searchMock = async (query: string, scope: string | null): Promise<SearchResponse> => {
    await delay();
    const sections: Section[] = [];
    if (scope === null) {
      const found = parseScope(query);
      if (found) {
        const scoped = found.scope.command
          ? { sections: [], scope: null }
          : await searchMock(found.rest, found.scope.id);
        return { ...scoped, scope: found };
      }
    } else {
      // Scoped: apps or commands only, every item for an empty query.
      const items =
        scope === "apps"
          ? ITEMS.flatMap((item) =>
              query.trim() ? (matchItem(query, item) ?? []) : [scored(item, 0, [])],
            )
          : scope === "commands"
            ? commands.flatMap((command) =>
                query.trim()
                  ? (matchItem(query, command.item) ?? [])
                  : [scored(command.item, 0, [])],
              )
            : [];
      items.sort(byScore);
      if (items.length) {
        const [kind, title] =
          scope === "apps"
            ? (["applications", "Applications"] as const)
            : (["commands", "Commands"] as const);
        sections.push({ kind, title, items: items.slice(0, 40) });
      }
      return { sections, scope: null };
    }
    const answer = answerSection(query);
    if (answer) sections.push(answer);
    const apps = ITEMS.flatMap((item) => matchItem(query, customized(item, settings)) ?? [])
      .sort(byScore)
      .slice(0, 8);
    if (apps.length) sections.push({ kind: "applications", title: "Applications", items: apps });
    for (const [kind, title] of [
      ["commands", "Commands"],
      ["systemCommands", "System"],
    ] as const) {
      const items = commands
        .filter((command) => command.section === kind)
        .flatMap((command) => matchItem(query, customized(command.item, settings)) ?? [])
        .sort(byScore)
        .slice(0, 8);
      if (items.length) sections.push({ kind, title, items });
    }
    const fallbacks = commands.filter((command) => command.fallback);
    if (fallbacks.length) {
      sections.push({
        kind: "fallback",
        title: `Use “${query.trim()}” with…`,
        items: fallbacks.map((command) => scored(command.item, 0, [])),
      });
    }
    return { sections, scope: null };
  };

  const emptyStateMock = async (): Promise<SearchResponse> => {
    await delay();
    const sections: Section[] = [];
    const pinned = settings.favorites.flatMap((id) => findItem(id) ?? []);
    if (pinned.length) {
      sections.push({
        kind: "favorites",
        title: "Favorites",
        items: pinned.map((item) => scored(item, 0, [])),
      });
    }
    const items = (
      recent.length
        ? recent
        : ["apps:terminal", "apps:web-browser", "apps:notes", "apps:calendar", "apps:code-editor"]
    )
      .filter((id) => !settings.favorites.includes(id))
      .flatMap((id) => findItem(id) ?? [])
      .map((item) => scored(item, 0, []));
    if (items.length) sections.push({ kind: "recent", title: "Recent", items });
    return { sections, scope: null };
  };

  const runActionMock = async ({
    query,
    itemId,
    actionId,
    arguments: values,
    confirmed,
  }: RunAction): Promise<ActionOutcome> => {
    await delay();
    if (itemId === "calculator:answer") {
      const value = answerSection(query)?.items[0]?.item.title ?? "";
      return carryOut(
        actionId === "paste"
          ? { type: "pasteText", text: value }
          : { type: "copyText", text: value },
      );
    }
    if (actionId.startsWith("user.")) {
      const item = findItem(itemId) ?? notFound(itemId);
      const outcome = customizeAction(actionId, item, {
        settings,
        titleOf: (id) => findItem(id)?.title ?? id,
        changed: resultsChanged,
        push: (view) => ({ type: "push", view: openView(view) }),
      });
      return outcome ?? notFound(actionId);
    }
    const command = commands.find((c) => c.item.id === itemId);
    if (command) {
      command.item.arguments.forEach((spec, index) => {
        if (spec.required && !values[index]?.trim())
          throw { kind: "invalidArgument", message: `${spec.placeholder} is required` };
      });
      const outcome = command.run({ arguments: values, confirmed, openView });
      if (outcome.type !== "confirm") {
        remember(itemId);
        rememberedValues.set(
          itemId,
          command.item.arguments.map((spec, index) =>
            spec.kind.type === "password" ? "" : (values[index] ?? ""),
          ),
        );
      }
      return carryOut(outcome);
    }
    if (!itemId.startsWith("apps:")) notFound(itemId);
    remember(itemId);
    if (actionId === "copy-path") {
      return carryOut({
        type: "copyText",
        text: `/usr/share/applications/${itemId.slice(5)}.desktop`,
      });
    }
    return carryOut({ type: "close" });
  };

  return {
    async search(query, scope) {
      return withLinkActions(await searchMock(query, scope));
    },
    async scopes() {
      return SCOPES;
    },
    async completeScope(text) {
      const wanted = text.trim().toLowerCase();
      if (!wanted) return null;
      return (
        SCOPES.find((scope) => scope.keywords.includes(wanted)) ??
        SCOPES.find(
          (scope) =>
            scope.title.toLowerCase().startsWith(wanted) ||
            scope.keywords.some((keyword) => keyword.startsWith(wanted)),
        ) ??
        null
      );
    },
    async openScope(scopeId, query) {
      await delay();
      const command = commands.find(
        (candidate) => candidate.item.id === SCOPES.find((s) => s.id === scopeId)?.command,
      );
      if (!command) notFound(scopeId);
      const outcome = command.run({ arguments: [], confirmed: false, openView });
      if (outcome.type === "push" && query) {
        const view = viewOf(outcome.view.id);
        view.query = query;
        outcome.view.view = view.render(query);
      }
      return carryOut(outcome);
    },
    async emptyState() {
      return withLinkActions(await emptyStateMock());
    },
    async runAction(request) {
      if (request.actionId === COPY_DEEP_LINK) {
        await delay();
        const [provider, ...key] = request.itemId.split(":");
        const values = new URLSearchParams();
        const specs = commands.find((c) => c.item.id === request.itemId)?.item.arguments ?? [];
        specs.forEach((spec, index) => {
          const value = request.arguments[index];
          if (value && spec.kind.type !== "password") values.set(spec.name, value);
        });
        const query = values.size ? `?${values}` : "";
        return carryOut({
          type: "copyText",
          text: `spellbar://commands/${encodeURIComponent(provider ?? "")}/${encodeURIComponent(key.join(":"))}${query}`,
        });
      }
      const outcome = await runActionMock(request);
      // Like the engine, remember what was searched once the action went through.
      const query = request.query.trim();
      if (query && outcome.type !== "confirm" && !request.actionId.startsWith("user."))
        history = [query, ...history.filter((entry) => entry !== query)];
      return outcome;
    },
    async searchHistory() {
      return [...history];
    },
    async rememberedArguments(itemId) {
      return rememberedValues.get(itemId) ?? [];
    },
    async viewSearch(viewId, query): Promise<View> {
      await delay();
      const view = viewOf(viewId);
      view.query = query;
      return view.render(query);
    },
    async viewAction({ viewId, itemId, actionId, form }) {
      await delay();
      return carryOut(viewOf(viewId).perform(itemId, actionId, form ?? null));
    },
    async viewDropdown(viewId, value) {
      await delay();
      const view = viewOf(viewId);
      view.setDropdown?.(value);
      return view.render(view.query);
    },
    async viewSelect(viewId, itemId) {
      selections.push({ viewId, itemId });
      views.get(viewId)?.select?.(itemId);
    },
    async viewLoadMore(viewId) {
      await delay();
      const view = viewOf(viewId);
      view.loadMore?.();
      return view.render(view.query);
    },
    async pickFiles(_title, multiple, directories) {
      if (directories) return ["/home/ada/Projects"];
      return multiple ? ["/home/ada/notes.md", "/home/ada/todo.txt"] : ["/home/ada/notes.md"];
    },
    async closeView(viewId) {
      views.delete(viewId);
    },
    async closeAllViews() {
      views.clear();
    },
    async emojiProbes() {
      return [];
    },
    async setEmojiSupport() {},
    async openUrl() {
      hideWindow();
    },
    async resetRanking() {},
    async openSettings(page) {
      settingsOpened.push(page);
      hideWindow();
    },
    async hideBar() {
      hideWindow();
    },
    perfMark() {},
    async setBarExpanded(expanded, animate) {
      expansions.push({ expanded, animate });
    },
    onBarPreferencesChanged: (listener) => listen(barListeners, listener),
    expansions: () => [...expansions],
    setBarPreferences(next) {
      barPreferences = { ...barPreferences, ...next };
      for (const listener of barListeners) listener(barPreferences);
    },
    async hudDone() {},
    onPickerStarted(listener) {
      const unlisten = listen(pickerListeners, listener);
      const waiting = picker;
      if (waiting) queueMicrotask(() => pickerListeners.has(listener) && listener(waiting));
      return unlisten;
    },
    async pickerPixels(frame) {
      return gradient(frame.width, frame.height);
    },
    async pickerDone(generation, point) {
      if (picker?.generation !== generation) return;
      picker = null;
      pickerAnswers.push({ generation, point });
    },
    onAlertsChanged(listener) {
      const unlisten = listen(alertListeners, listener);
      queueMicrotask(() => alertListeners.has(listener) && listener(alerts));
      return unlisten;
    },
    async alertDismiss(id) {
      answerAlert(id, false);
    },
    async alertPerform(id) {
      answerAlert(id, true);
    },
    onBarShown(listener) {
      const unlisten = listen(shown, listener);
      if (visible) queueMicrotask(() => shown.has(listener) && listener(presented));
      return unlisten;
    },
    onBarHidden: (listener) => listen(hidden, listener),
    onHudMessage: (listener) => listen(hudListeners, listener),
    onViewChanged: (listener) => listen(viewListeners, listener),
    onViewToast: (listener) => listen(toastListeners, listener),
    toast(viewId, toast) {
      for (const listener of toastListeners) listener(viewId, toast);
    },
    selections: () => [...selections],
    onViewsClosed: (listener) => listen(closedListeners, listener),
    closeViews(closed) {
      for (const listener of closedListeners) listener(closed);
    },
    onResultsChanged: (listener) => listen(resultListeners, listener),
    ...widgets,
    onPluginQuestion: (listener) => listen(questionListeners, listener),
    async answerPluginQuestion(id, choice) {
      questions.get(id)?.(choice);
      questions.delete(id);
    },
    ask(question) {
      lastQuestionId += 1;
      const id = lastQuestionId;
      return new Promise((resolve) => {
        questions.set(id, resolve);
        for (const listener of questionListeners) listener({ ...question, id });
      });
    },
    onAppearanceChanged: () => () => {},
    themeSource: async () => null,
    onThemesChanged: () => () => {},
    onThemePreview: () => () => {},
    iconUrl: iconDataUrl,
    mediaUrl: mediaDataUrl,
    openViews: () => views.size,
    settingsOpened: () => [...settingsOpened],
    show({ reset = false } = {}) {
      visible = true;
      presented = { view: null, search: null, reset };
      for (const listener of shown) listener(presented);
    },
    present(view, icon) {
      visible = true;
      presented = { view: { view: openView(view), icon }, search: null, reset: false };
      for (const listener of shown) listener(presented);
    },
    presentSearch(query, item) {
      const command = item && commands.find((candidate) => candidate.item.id === item.id);
      const kind = command?.section ?? "commands";
      const shownItem = command && customized(command.item, settings);
      visible = true;
      presented = {
        view: null,
        reset: false,
        search: {
          query,
          item: shownItem
            ? {
                results: withLinkActions({
                  scope: null,
                  sections: [
                    {
                      kind,
                      title: kind === "systemCommands" ? "System" : "Commands",
                      items: [scored(shownItem, 0, [])],
                    },
                  ],
                }),
                arguments: item.arguments ?? [],
                focus: item.focus ?? null,
                confirmation: item.confirmation ?? null,
              }
            : null,
        },
      };
      for (const listener of shown) listener(presented);
    },
    hud(message, failed = false) {
      for (const listener of hudListeners) listener(message, failed);
    },
    startPicker(width, height) {
      picker = { generation: (picker?.generation ?? pickerAnswers.length) + 1, width, height };
      const frame = picker;
      for (const listener of pickerListeners) listener(frame);
    },
    pickerAnswers: () => [...pickerAnswers],
    alert(title, body, action) {
      lastAlertId += 1;
      alerts = [
        { id: lastAlertId, title, body, action: action ?? null, shownAtMs: Date.now() },
        ...alerts,
      ];
      for (const listener of alertListeners) listener(alerts);
      return lastAlertId;
    },
    alertAnswers: () => [...alertAnswers],
    advanceScripts({ line, finish, inline }) {
      if (line !== undefined) scripts.output.push(line);
      if (finish) scripts.running = false;
      if (line !== undefined || finish) {
        for (const [id, view] of views)
          if (view.title === "Build Project") for (const listener of viewListeners) listener(id);
      }
      if (inline !== undefined) {
        scripts.inline = inline;
        const weather = commands.find((command) => command.item.id.endsWith("/weather.sh"));
        if (weather) weather.item.subtitle = inline;
        for (const listener of resultListeners) listener();
      }
    },
  };
}
