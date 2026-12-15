// Words and numbers of the privacy dashboard (EXT-11), kept apart from the page so they can be
// tested alone.

import { useEffect, useState } from "react";
import type { AuditRow, DataStoreKind, ToolPolicy } from "./types";

/** How often `useNow` moves on: "3 minutes ago" needs no finer steps. */
const CLOCK_MS = 30_000;

/** The current time, brought up to date every half minute, for "… ago" texts that stay open. */
export function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), CLOCK_MS);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/** "1.8 KB": sizes in powers of 1024, as file managers show them. */
export function formatBytes(bytes: number | null): string {
  const value = Math.max(0, bytes ?? 0);
  if (value < 1024) return `${value} ${value === 1 ? "byte" : "bytes"}`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = value / 1024;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size < 10 ? size.toFixed(1) : Math.round(size)} ${units[unit]}`;
}

/** "just now", "3 minutes ago", "2 days ago"; `time` and `now` in milliseconds. */
export function timeAgo(time: number | null, now: number): string {
  if (time == null) return "never";
  const seconds = Math.max(0, Math.round((now - time) / 1000));
  if (seconds < 10) return "just now";
  const steps: [number, string][] = [
    [86_400 * 365, "year"],
    [86_400 * 30, "month"],
    [86_400, "day"],
    [3_600, "hour"],
    [60, "minute"],
    [1, "second"],
  ];
  for (const [size, unit] of steps) {
    if (seconds >= size) {
      const count = Math.floor(seconds / size);
      return `${count} ${unit}${count === 1 ? "" : "s"} ago`;
    }
  }
  return "just now";
}

/** "in 41 seconds", "in 4 minutes". */
export function timeUntil(seconds: number | null): string {
  if (seconds == null) return "not scheduled";
  if (seconds < 1) return "now";
  if (seconds < 90)
    return `in ${Math.round(seconds)} second${Math.round(seconds) === 1 ? "" : "s"}`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 90) return `in ${minutes} minutes`;
  return `in ${Math.round(minutes / 60)} hours`;
}

/** "312 ms", "15.0 s". */
export function formatDuration(ms: number | null): string {
  const value = Math.max(0, ms ?? 0);
  return value < 1000 ? `${Math.round(value)} ms` : `${(value / 1000).toFixed(1)} s`;
}

const CAPABILITY_TITLES: Record<string, string> = {
  network: "Network",
  "fs.read": "Read Files",
  "fs.write": "Write Files",
  clipboard: "Clipboard",
  "clipboard.history": "Clipboard History",
  shell: "Run Programs",
  selection: "Selected Text",
  apps: "Apps",
  windows: "Windows",
  notifications: "Notifications",
  "system.stats": "System Load",
  ai: "AI Model",
  "ai.tools": "Model Tools",
  "ai.provider": "AI Providers",
  oauth: "Sign In",
};

/** How a model tool's calls are approved, as the settings offer it. */
export const TOOL_POLICIES: readonly { value: ToolPolicy; label: string }[] = [
  { value: "ask", label: "Always ask" },
  { value: "ask-once", label: "Ask once per chat" },
  { value: "allow", label: "Allow" },
  { value: "off", label: "Off" },
];

/** The title of a capability key: `network` → "Network". */
export function capabilityTitle(key: string): string {
  return CAPABILITY_TITLES[key] ?? key.charAt(0).toUpperCase() + key.slice(1);
}

/**
 * What a log entry did, in one line. Web requests show method, host, status and size; their
 * bodies are never logged.
 */
export function auditDetail(row: AuditRow): string {
  if (row.method) {
    const parts = [`${row.method} ${row.detail}`];
    if (row.status != null) parts.push(String(row.status));
    if (row.bytes != null) parts.push(formatBytes(row.bytes));
    return parts.join(" · ");
  }
  return row.detail;
}

/** Whether an entry was allowed and carried out, refused, or allowed but failed. */
export function auditOutcome(row: AuditRow): { tone: "ok" | "denied" | "failed"; text: string } {
  if (!row.allowed) return { tone: "denied", text: row.reason ?? "Refused" };
  if (row.error) return { tone: "failed", text: row.error };
  return { tone: "ok", text: "Allowed" };
}

/** For an entry that stands for coalesced repeats: how often, and until when. */
export interface AuditRepeats {
  /** "240 times". */
  times: string;
  /** "until 13:58", or "until Dec 14, 23:50" for a run that ended on another day. */
  until: string;
  /** The whole span, for a tooltip. */
  title: string;
}

/** The repeats an entry stands for, or `null` for a single request. Its `time` is the first. */
export function auditRepeats(row: AuditRow, now: number): AuditRepeats | null {
  const count = row.count ?? 1;
  if (count <= 1) return null;
  const time = row.time ?? 0;
  const first = new Date(time);
  const last = new Date(Math.max(time, row.lastTime ?? time));
  const clock: Intl.DateTimeFormatOptions = { hour: "2-digit", minute: "2-digit" };
  const today = last.toDateString() === new Date(now).toDateString();
  const until = today
    ? last.toLocaleTimeString(undefined, clock)
    : last.toLocaleString(undefined, { month: "short", day: "numeric", ...clock });
  const times = `${count.toLocaleString()} times`;
  return {
    times,
    until: `until ${until}`,
    title: `${times}, from ${first.toLocaleString()} to ${last.toLocaleString()}`,
  };
}

/** Labels of the app's own data. */
export const STORE_TEXT: Record<
  DataStoreKind,
  { title: string; entries: [string, string]; clear: string; confirm: string; message: string }
> = {
  clipboard: {
    title: "Clipboard History",
    entries: ["clip", "clips"],
    clear: "Clear…",
    confirm: "Clear History",
    message: "Every clip is deleted from this computer, pinned ones too. This can't be undone.",
  },
  fileIndex: {
    title: "File Index",
    entries: ["file", "files"],
    clear: "Rebuild…",
    confirm: "Rebuild Index",
    message:
      "The names and paths of indexed files are forgotten and read again from disk. File search finds less until it is done.",
  },
  contentIndex: {
    title: "Content Index",
    entries: ["file", "files"],
    clear: "Clear…",
    confirm: "Clear and Read Again",
    message:
      "The text read from indexed files and recognized in images is deleted, then read again from disk in the background. Content search finds less until it is done.",
  },
  ranking: {
    title: "Ranking",
    entries: ["learned pick", "learned picks"],
    clear: "Reset…",
    confirm: "Reset Ranking",
    message:
      "Spellbar forgets which results you picked for what you typed. Results go back to their usual order.",
  },
  searchHistory: {
    title: "Search History",
    entries: ["search", "searches"],
    clear: "Clear…",
    confirm: "Clear History",
    message: "The searches typed in the bar are forgotten.",
  },
  arguments: {
    title: "Remembered Arguments",
    entries: ["value", "values"],
    clear: "Clear…",
    confirm: "Clear Values",
    message: "Commands no longer fill in the values they last ran with.",
  },
};

/** "42 clips · 1.3 MB". */
export function storeSummary(kind: DataStoreKind, entries: number | null, bytes: number | null) {
  const [one, many] = STORE_TEXT[kind].entries;
  const count = entries ?? 0;
  return `${count.toLocaleString("en-US")} ${count === 1 ? one : many} · ${formatBytes(bytes)}`;
}

/** The periods the audit log can be narrowed to, in milliseconds back from now. */
export const PERIODS = [
  { value: "hour", label: "Last Hour", ms: 3_600_000 },
  { value: "day", label: "Last 24 Hours", ms: 86_400_000 },
  { value: "week", label: "Last 7 Days", ms: 7 * 86_400_000 },
  { value: "all", label: "All Time", ms: null },
] as const;

export type Period = (typeof PERIODS)[number]["value"];
