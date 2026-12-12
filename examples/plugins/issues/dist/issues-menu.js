// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit.

// src/issues-menu.tsx
import { clipboard, Tray, usePromise } from "@glinto/api";

// src/store.ts
import { LocalStorage } from "@glinto/api";
var KEY = "issues";
var SAMPLE = [
  {
    number: 1,
    title: "Search ignores accents",
    body: "Typing `cafe` does not find **Caf\xE9**. Search should fold diacritics.",
    author: "Grace",
    labels: ["bug", "search"],
    state: "open",
    priority: "high",
    created: "2026-11-02T09:30:00Z"
  },
  {
    number: 2,
    title: "Dark theme for the settings window",
    body: "The settings window should follow the system appearance.",
    author: "Linus",
    labels: ["enhancement"],
    state: "open",
    priority: "normal",
    created: "2026-11-14T16:05:00Z"
  },
  {
    number: 3,
    title: "Crash when the clipboard holds an image",
    body: "Steps:\n\n1. Copy an image\n2. Open clipboard history\n\nExpected: a thumbnail.",
    author: "Ada",
    labels: ["bug", "clipboard"],
    state: "closed",
    priority: "high",
    created: "2026-10-28T11:00:00Z"
  },
  {
    number: 4,
    title: "Document the plugin API",
    body: "A getting-started guide with a list, a form and a background command.",
    author: "Ada",
    labels: ["docs"],
    state: "open",
    priority: "low",
    created: "2026-12-01T08:15:00Z"
  }
];
async function loadIssues() {
  const stored = await LocalStorage.getItem(KEY);
  if (stored === void 0) {
    await saveIssues(SAMPLE);
    return SAMPLE;
  }
  return JSON.parse(stored);
}
async function saveIssues(issues) {
  await LocalStorage.setItem(KEY, JSON.stringify(issues));
}

// src/issues-menu.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function IssuesMenu() {
  const { data: issues = [], isLoading } = usePromise(loadIssues);
  const open = issues.filter((issue) => issue.state === "open");
  return /* @__PURE__ */ jsxs(Tray, { title: isLoading ? "Issues" : `${open.length} open`, tooltip: "Open issues", children: [
    /* @__PURE__ */ jsx(Tray.Section, { title: "Open Issues", children: open.map((issue) => /* @__PURE__ */ jsx(
      Tray.Item,
      {
        title: `#${issue.number} ${issue.title}`,
        onAction: () => clipboard.copy(issue.title)
      },
      issue.number
    )) }),
    /* @__PURE__ */ jsx(Tray.Separator, {}),
    /* @__PURE__ */ jsx(Tray.Item, { title: "Refresh", onAction: () => void 0 })
  ] });
}
export {
  IssuesMenu as default
};
