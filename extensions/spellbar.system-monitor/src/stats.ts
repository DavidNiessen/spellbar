// Readings of the system load and how they read in words.
import type { SystemStats } from "@spellbar/api";

const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** Bytes in the largest unit that keeps the number at least 1: "1.5 GB". */
export function bytes(value: number): string {
  let amount = Math.max(0, value);
  let unit = 0;
  while (amount >= 1024 && unit < UNITS.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${amount.toFixed(amount >= 100 || unit === 0 ? 0 : 1)} ${UNITS[unit]}`;
}

/** Memory in use, in percent; null when unknown. */
export function memoryShare(stats: SystemStats): number | null {
  return stats.memory && stats.memory.total > 0
    ? (stats.memory.used / stats.memory.total) * 100
    : null;
}

/** The tone of a load: calm, busy or strained. */
export function tone(percent: number | null): "success" | "warning" | "danger" | "neutral" {
  if (percent === null) return "neutral";
  if (percent >= 90) return "danger";
  if (percent >= 70) return "warning";
  return "success";
}

/** A short summary for copying: "CPU 12% · Memory 8.1 GB of 16.0 GB (51%) · ↓ 1.2 MB/s ↑ 40 KB/s". */
export function summaryText(stats: SystemStats): string {
  const parts: string[] = [];
  if (stats.cpu) parts.push(`CPU ${Math.round(stats.cpu.usage)}%`);
  const share = memoryShare(stats);
  if (stats.memory && share !== null) {
    parts.push(
      `Memory ${bytes(stats.memory.used)} of ${bytes(stats.memory.total)} (${Math.round(share)}%)`,
    );
  }
  if (stats.network) {
    parts.push(
      `↓ ${bytes(stats.network.receivedPerSecond)}/s ↑ ${bytes(stats.network.transmittedPerSecond)}/s`,
    );
  }
  return parts.join(" · ") || "The system load cannot be read here";
}

/** The overview as Markdown. */
export function overviewMarkdown(stats: SystemStats, cpuHistory: number[]): string {
  const share = memoryShare(stats);
  const bar = (percent: number) => {
    const filled = Math.round(Math.min(Math.max(percent, 0), 100) / 5);
    return `${"█".repeat(filled)}${"░".repeat(20 - filled)}`;
  };
  const rows = [
    "| | Now | |",
    "| --- | --- | --- |",
    stats.cpu
      ? `| **Processor** | ${Math.round(stats.cpu.usage)}% | \`${bar(stats.cpu.usage)}\` |`
      : "| **Processor** | — | |",
    stats.memory && share !== null
      ? `| **Memory** | ${bytes(stats.memory.used)} of ${bytes(stats.memory.total)} | \`${bar(share)}\` |`
      : "| **Memory** | — | |",
    stats.network
      ? `| **Download** | ${bytes(stats.network.receivedPerSecond)}/s | ${bytes(stats.network.receivedTotal)} since start |`
      : "| **Download** | — | |",
    stats.network
      ? `| **Upload** | ${bytes(stats.network.transmittedPerSecond)}/s | ${bytes(stats.network.transmittedTotal)} since start |`
      : "| **Upload** | — | |",
  ];
  const average = cpuHistory.length
    ? cpuHistory.reduce((sum, value) => sum + value, 0) / cpuHistory.length
    : null;
  const footer =
    average === null
      ? ""
      : `\n\nAverage processor use over the last ${cpuHistory.length} readings: **${Math.round(average)}%**.`;
  return `## System Load\n\n${rows.join("\n")}${footer}`;
}
