import type { Backend } from "./backend";
import type { Item, ScoredItem, SearchResponse, Section } from "./types";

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
      matchedField: "title",
      aliasExact: false,
      titleExact: false,
      titlePrefix: false,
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
    accessories: [{ type: "tag", text: "Math" }],
    actions: [
      { id: "copy", title: "Copy Answer", shortcut: "Enter", style: "regular" },
      { id: "paste", title: "Paste Answer", shortcut: "mod+Enter", style: "regular" },
    ],
    arguments: [],
  };
  return { kind: "answer", title: "Calculator", items: [scored(item, 1000, [])] };
}

function iconDataUrl(appId: string, size: number): string {
  const app = COLORS.get(appId);
  const [from, to] = app?.colors ?? ["#a1a1aa", "#52525b"];
  const letter = (app?.name ?? appId).charAt(0).toUpperCase();
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs><rect x="4" y="4" width="56" height="56" rx="14" fill="url(#g)"/><text x="32" y="42" font-family="system-ui,sans-serif" font-size="28" font-weight="600" text-anchor="middle" fill="white">${letter}</text></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

export interface MockOptions {
  /** Artificial latency per command, to exercise loading states. */
  latencyMs?: number;
}

/** Creates the in-memory backend. */
export function createMockBackend({ latencyMs = 0 }: MockOptions = {}): Backend & {
  /** Simulates the main process showing the bar (as the hotkey would). */
  show(): void;
  /** Simulates the main process sending a HUD message. */
  hud(message: string): void;
} {
  const shown = new Set<() => void>();
  const hidden = new Set<() => void>();
  const hudListeners = new Set<(message: string) => void>();
  const recent: string[] = [];
  let visible = false;
  const hideWindow = () => {
    visible = false;
    for (const listener of hidden) listener();
  };
  const delay = () => new Promise((resolve) => setTimeout(resolve, latencyMs));

  const listen = <T>(set: Set<T>, listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };

  return {
    async search(query): Promise<SearchResponse> {
      await delay();
      const sections: Section[] = [];
      const answer = answerSection(query);
      if (answer) sections.push(answer);
      const apps = ITEMS.flatMap((item) => {
        const result =
          match(query, item.title) ??
          (item.keywords.some((k) => match(query, k)) ? { score: 1, ranges: [] } : null);
        return result ? [scored(item, result.score, result.ranges)] : [];
      })
        .sort((a, b) => (b.score ?? 0) - (a.score ?? 0))
        .slice(0, 8);
      if (apps.length) sections.push({ kind: "applications", title: "Applications", items: apps });
      return { sections };
    },
    async emptyState() {
      await delay();
      const items = (
        recent.length
          ? recent
          : ["apps:terminal", "apps:web-browser", "apps:notes", "apps:calendar", "apps:code-editor"]
      )
        .flatMap((id) => ITEMS.filter((item) => item.id === id))
        .map((item) => scored(item, 0, []));
      return { sections: [{ kind: "recent", title: "Recent", items }] };
    },
    async runAction(query, itemId, actionId) {
      await delay();
      if (itemId === "calculator:answer") {
        const value = answerSection(query)?.items[0]?.item.title ?? "";
        hideWindow();
        if (actionId === "copy")
          for (const listener of hudListeners) listener("Copied to Clipboard");
        return actionId === "paste"
          ? { type: "pasteText", text: value }
          : { type: "copyText", text: value };
      }
      if (!itemId.startsWith("apps:"))
        throw { kind: "notFound", message: `No item with ID ${itemId}` };
      const index = recent.indexOf(itemId);
      if (index !== -1) recent.splice(index, 1);
      recent.unshift(itemId);
      hideWindow();
      if (actionId === "copy-path") {
        for (const listener of hudListeners) listener("Copied to Clipboard");
        return { type: "copyText", text: `/usr/share/applications/${itemId.slice(5)}.desktop` };
      }
      return { type: "close" };
    },
    async resetRanking() {},
    async hideBar() {
      hideWindow();
    },
    async hudDone() {},
    onBarShown(listener) {
      const unlisten = listen(shown, listener);
      if (visible) queueMicrotask(() => shown.has(listener) && listener());
      return unlisten;
    },
    onBarHidden: (listener) => listen(hidden, listener),
    onHudMessage: (listener) => listen(hudListeners, listener),
    appIconUrl: iconDataUrl,
    show() {
      visible = true;
      for (const listener of shown) listener();
    },
    hud(message) {
      for (const listener of hudListeners) listener(message);
    },
  };
}
