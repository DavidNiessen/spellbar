// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit.

// src/count-open.ts
import { updateCommandMetadata } from "@glinto/api";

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

// src/count-open.ts
async function countOpen() {
  const issues = await loadIssues();
  const open = issues.filter((issue) => issue.state === "open").length;
  await updateCommandMetadata({ subtitle: open === 1 ? "1 open issue" : `${open} open issues` });
}
export {
  countOpen as default
};
