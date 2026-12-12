// The issues, kept in the plugin's LocalStorage as one JSON list.
import { LocalStorage } from "@spellbar/api";

export interface Issue {
  number: number;
  title: string;
  body: string;
  author: string;
  labels: string[];
  state: "open" | "closed";
  priority: "low" | "normal" | "high";
  created: string;
  /** When it should be fixed, as an ISO date. */
  due?: string;
}

const KEY = "issues";

const SAMPLE: Issue[] = [
  {
    number: 1,
    title: "Search ignores accents",
    body: "Typing `cafe` does not find **Café**. Search should fold diacritics.",
    author: "Grace",
    labels: ["bug", "search"],
    state: "open",
    priority: "high",
    created: "2026-11-02T09:30:00Z",
  },
  {
    number: 2,
    title: "Dark theme for the settings window",
    body: "The settings window should follow the system appearance.",
    author: "Linus",
    labels: ["enhancement"],
    state: "open",
    priority: "normal",
    created: "2026-11-14T16:05:00Z",
  },
  {
    number: 3,
    title: "Crash when the clipboard holds an image",
    body: "Steps:\n\n1. Copy an image\n2. Open clipboard history\n\nExpected: a thumbnail.",
    author: "Ada",
    labels: ["bug", "clipboard"],
    state: "closed",
    priority: "high",
    created: "2026-10-28T11:00:00Z",
  },
  {
    number: 4,
    title: "Document the plugin API",
    body: "A getting-started guide with a list, a form and a background command.",
    author: "Ada",
    labels: ["docs"],
    state: "open",
    priority: "low",
    created: "2026-12-01T08:15:00Z",
  },
];

export async function loadIssues(): Promise<Issue[]> {
  const stored = await LocalStorage.getItem<string>(KEY);
  if (stored === undefined) {
    await saveIssues(SAMPLE);
    return SAMPLE;
  }
  return JSON.parse(stored) as Issue[];
}

export async function saveIssues(issues: Issue[]): Promise<void> {
  await LocalStorage.setItem(KEY, JSON.stringify(issues));
}

export async function addIssue(issue: Omit<Issue, "number" | "created" | "state">): Promise<Issue> {
  const issues = await loadIssues();
  const created: Issue = {
    ...issue,
    number: Math.max(0, ...issues.map((existing) => existing.number)) + 1,
    created: new Date().toISOString(),
    state: "open",
  };
  await saveIssues([...issues, created]);
  return created;
}

export const LABELS = ["bug", "enhancement", "docs", "search", "clipboard"];

export const priorityIcon = { low: "🟢", normal: "🟡", high: "🔴" } as const;
