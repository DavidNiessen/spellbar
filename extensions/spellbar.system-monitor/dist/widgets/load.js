// Built from src/ by @spellbar/cli; do not edit.

// src/widgets/load.tsx
import { getSystemStats, usePromise, Widget } from "@spellbar/api";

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
function tone(percent) {
  if (percent === null) return "neutral";
  if (percent >= 90) return "danger";
  if (percent >= 70) return "warning";
  return "success";
}

// src/widgets/load.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function Load({ size }) {
  const { data, error } = usePromise(getSystemStats);
  if (error) {
    return /* @__PURE__ */ jsx(Widget, { title: "System Load", children: /* @__PURE__ */ jsx(
      Widget.Empty,
      {
        message: "Run “System Overview” once to allow reading the system load.",
        icon: { glyph: "cpu" }
      }
    ) });
  }
  const cpu = data?.cpu ? Math.round(data.cpu.usage) : null;
  const share = data ? memoryShare(data) : null;
  if (size === "small") {
    return /* @__PURE__ */ jsx(Widget, { title: "Processor", children: /* @__PURE__ */ jsx(
      Widget.Gauge,
      {
        value: cpu ?? 0,
        text: cpu === null ? "—" : `${cpu}%`,
        label: "CPU",
        style: "ring",
        tone: tone(cpu)
      }
    ) });
  }
  return /* @__PURE__ */ jsx(Widget, { title: "System Load", children: /* @__PURE__ */ jsxs(Widget.Tiles, { children: [
    /* @__PURE__ */ jsx(
      Widget.Tile,
      {
        value: cpu === null ? "—" : `${cpu}%`,
        label: "Processor",
        icon: { glyph: "cpu" },
        tone: tone(cpu)
      }
    ),
    /* @__PURE__ */ jsx(
      Widget.Tile,
      {
        value: share === null ? "—" : `${Math.round(share)}%`,
        label: data?.memory ? `of ${bytes(data.memory.total)}` : "Memory",
        icon: { glyph: "hard-drive" },
        tone: tone(share)
      }
    ),
    /* @__PURE__ */ jsx(
      Widget.Tile,
      {
        value: data?.network ? `${bytes(data.network.receivedPerSecond)}/s` : "—",
        label: "Download",
        icon: { glyph: "network" }
      }
    )
  ] }) });
}
export {
  Load as default
};
