// Built from src/ by @spellbar/cli; do not edit.

// src/widgets/focus.tsx
import {
  Action,
  ActionPanel,
  getPreferenceValues,
  LocalStorage,
  Widget
} from "@spellbar/api";
import { useEffect, useState } from "react";
import { jsx, jsxs } from "react/jsx-runtime";
var SESSION_MINUTES = 25;
function day(offset = 0) {
  const date = /* @__PURE__ */ new Date();
  date.setDate(date.getDate() - offset);
  return date.toISOString().slice(0, 10);
}
function lastWeek(history) {
  return Array.from({ length: 7 }, (_, index) => history[day(6 - index)] ?? 0);
}
function Focus({ size }) {
  const goal = Number(getPreferenceValues().goal) || 120;
  const [history, setHistory] = useState({});
  useEffect(() => {
    LocalStorage.getItem("history").then((saved) => {
      if (saved) setHistory(JSON.parse(saved));
    });
  }, []);
  const save = async (next) => {
    const week2 = new Set(Array.from({ length: 7 }, (_, index) => day(index)));
    const kept = Object.fromEntries(Object.entries(next).filter(([date]) => week2.has(date)));
    await LocalStorage.setItem("history", JSON.stringify(kept));
    setHistory(kept);
  };
  const today = history[day()] ?? 0;
  const actions = /* @__PURE__ */ jsxs(ActionPanel, { children: [
    /* @__PURE__ */ jsx(
      Action,
      {
        title: `Log ${SESSION_MINUTES} Minutes`,
        onAction: () => save({ ...history, [day()]: today + SESSION_MINUTES })
      }
    ),
    /* @__PURE__ */ jsx(Action, { title: "Start Today Over", onAction: () => save({ ...history, [day()]: 0 }) })
  ] });
  const tone = today >= goal ? "success" : "accent";
  if (size === "small") {
    return /* @__PURE__ */ jsx(Widget, { title: "Focus", actions, children: /* @__PURE__ */ jsx(
      Widget.Gauge,
      {
        value: today,
        max: goal,
        label: "Today",
        text: `${today}m`,
        style: "ring",
        tone
      }
    ) });
  }
  const week = lastWeek(history);
  const chart = /* @__PURE__ */ jsx(
    Widget.Chart,
    {
      kind: "bar",
      points: week,
      value: `${today} min`,
      label: `today, goal ${goal}`,
      tone
    }
  );
  if (size === "medium") {
    return /* @__PURE__ */ jsx(Widget, { title: "Focus", actions, children: chart });
  }
  const total = week.reduce((sum, minutes) => sum + minutes, 0);
  return /* @__PURE__ */ jsxs(Widget, { title: "Focus", actions, children: [
    /* @__PURE__ */ jsxs(Widget.Tiles, { children: [
      /* @__PURE__ */ jsx(Widget.Tile, { value: `${today}m`, label: "Today", tone }),
      /* @__PURE__ */ jsx(Widget.Tile, { value: `${Math.round(total / 60)}h`, label: "This week" }),
      /* @__PURE__ */ jsx(Widget.Tile, { value: week.filter((minutes) => minutes >= goal).length, label: "Goals met" })
    ] }),
    chart
  ] });
}
export {
  Focus as default,
  lastWeek
};
