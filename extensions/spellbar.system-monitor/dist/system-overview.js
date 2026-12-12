// Built from src/ by @spellbar/cli; do not edit.

// src/system-overview.tsx
import { Action, ActionPanel, Detail, getSystemStats } from "@spellbar/api";
import { useEffect, useState } from "react";

// src/stats.ts
var UNITS = ["B", "KB", "MB", "GB", "TB"];
function bytes(value) {
  let amount = Math.max(0, value);
  let unit = 0;
  while (amount >= 1024 && unit < UNITS.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${amount.toFixed(amount >= 100 || unit === 0 ? 0 : 1)} ${UNITS[unit]}`;
}
function memoryShare(stats) {
  return stats.memory && stats.memory.total > 0 ? stats.memory.used / stats.memory.total * 100 : null;
}
function summaryText(stats) {
  const parts = [];
  if (stats.cpu) parts.push(`CPU ${Math.round(stats.cpu.usage)}%`);
  const share = memoryShare(stats);
  if (stats.memory && share !== null) {
    parts.push(
      `Memory ${bytes(stats.memory.used)} of ${bytes(stats.memory.total)} (${Math.round(share)}%)`
    );
  }
  if (stats.network) {
    parts.push(
      `↓ ${bytes(stats.network.receivedPerSecond)}/s ↑ ${bytes(stats.network.transmittedPerSecond)}/s`
    );
  }
  return parts.join(" · ") || "The system load cannot be read here";
}
function overviewMarkdown(stats, cpuHistory) {
  const share = memoryShare(stats);
  const bar = (percent) => {
    const filled = Math.round(Math.min(Math.max(percent, 0), 100) / 5);
    return `${"█".repeat(filled)}${"░".repeat(20 - filled)}`;
  };
  const rows = [
    "| | Now | |",
    "| --- | --- | --- |",
    stats.cpu ? `| **Processor** | ${Math.round(stats.cpu.usage)}% | \`${bar(stats.cpu.usage)}\` |` : "| **Processor** | — | |",
    stats.memory && share !== null ? `| **Memory** | ${bytes(stats.memory.used)} of ${bytes(stats.memory.total)} | \`${bar(share)}\` |` : "| **Memory** | — | |",
    stats.network ? `| **Download** | ${bytes(stats.network.receivedPerSecond)}/s | ${bytes(stats.network.receivedTotal)} since start |` : "| **Download** | — | |",
    stats.network ? `| **Upload** | ${bytes(stats.network.transmittedPerSecond)}/s | ${bytes(stats.network.transmittedTotal)} since start |` : "| **Upload** | — | |"
  ];
  const average = cpuHistory.length ? cpuHistory.reduce((sum, value) => sum + value, 0) / cpuHistory.length : null;
  const footer = average === null ? "" : `

Average processor use over the last ${cpuHistory.length} readings: **${Math.round(average)}%**.`;
  return `## System Load

${rows.join("\n")}${footer}`;
}

// src/system-overview.tsx
import { jsx, jsxs } from "react/jsx-runtime";
var REFRESH_SECONDS = 2;
var HISTORY = 30;
function SystemOverview() {
  const [stats, setStats] = useState(null);
  const [history, setHistory] = useState([]);
  const [error, setError] = useState(null);
  useEffect(() => {
    let current = true;
    const read = async () => {
      try {
        const next = await getSystemStats();
        if (!current) return;
        setStats(next);
        setError(null);
        const usage = next.cpu?.usage;
        if (usage !== void 0) setHistory((list) => [...list, usage].slice(-HISTORY));
      } catch (failure) {
        if (current) setError(failure.message);
      }
    };
    void read();
    const timer = setInterval(() => void read(), REFRESH_SECONDS * 1e3);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, []);
  if (error && !stats) {
    return /* @__PURE__ */ jsx(
      Detail,
      {
        markdown: `## The system load cannot be read

${error}

Allow **System Load** for System Monitor in Settings › Extensions, then open this command again.`
      }
    );
  }
  const share = stats ? memoryShare(stats) : null;
  return /* @__PURE__ */ jsx(
    Detail,
    {
      isLoading: stats === null,
      navigationTitle: "System Overview",
      markdown: stats ? overviewMarkdown(stats, history) : "## System Load\n\nReading…",
      metadata: stats ? /* @__PURE__ */ jsxs(Detail.Metadata, { children: [
        /* @__PURE__ */ jsx(
          Detail.Metadata.Label,
          {
            title: "Processor",
            text: stats.cpu ? `${Math.round(stats.cpu.usage)}%` : "—"
          }
        ),
        /* @__PURE__ */ jsx(
          Detail.Metadata.Label,
          {
            title: "Memory",
            text: share === null ? "—" : `${Math.round(share)}% used`
          }
        ),
        /* @__PURE__ */ jsx(
          Detail.Metadata.Label,
          {
            title: "Free Memory",
            text: stats.memory ? bytes(stats.memory.total - stats.memory.used) : "—"
          }
        ),
        /* @__PURE__ */ jsx(Detail.Metadata.Separator, {}),
        /* @__PURE__ */ jsx(
          Detail.Metadata.Label,
          {
            title: "Updated",
            text: new Date(stats.timestamp).toLocaleTimeString()
          }
        )
      ] }) : null,
      actions: stats ? /* @__PURE__ */ jsx(ActionPanel, { children: /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Summary", content: summaryText(stats) }) }) : null
    }
  );
}
export {
  REFRESH_SECONDS,
  SystemOverview as default
};
