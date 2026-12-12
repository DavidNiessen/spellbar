// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit.

// src/search-issues.tsx
import {
  Action as Action2,
  ActionPanel as ActionPanel2,
  confirmAlert,
  Detail,
  fetch,
  List,
  showToast as showToast2,
  Toast as Toast2,
  usePreferences,
  usePromise
} from "@glinto/api";
import { useState } from "react";

// src/issue-form.tsx
import {
  Action,
  ActionPanel,
  Form,
  getPreferenceValues,
  showToast,
  Toast,
  useNavigation
} from "@glinto/api";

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
async function addIssue(issue) {
  const issues = await loadIssues();
  const created = {
    ...issue,
    number: Math.max(0, ...issues.map((existing) => existing.number)) + 1,
    created: (/* @__PURE__ */ new Date()).toISOString(),
    state: "open"
  };
  await saveIssues([...issues, created]);
  return created;
}
var LABELS = ["bug", "enhancement", "docs", "search", "clipboard"];
var priorityIcon = { low: "\u{1F7E2}", normal: "\u{1F7E1}", high: "\u{1F534}" };

// src/issue-form.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function IssueForm({ onCreate }) {
  const { pop } = useNavigation();
  const { author } = getPreferenceValues();
  async function submit(values) {
    const title = String(values.title ?? "").trim();
    if (title.length < 4) {
      return { errors: { title: "Give the issue a title of at least four characters" } };
    }
    const toast = await showToast({ style: Toast.Style.Animated, title: "Creating issue\u2026" });
    const issue = await addIssue({
      title,
      body: String(values.body ?? ""),
      author,
      labels: [values.label, values.urgent ? "urgent" : ""].map(String).filter(Boolean),
      priority: values.urgent ? "high" : values.priority ?? "normal"
    });
    toast.style = Toast.Style.Success;
    toast.title = `Created issue #${issue.number}`;
    onCreate?.();
    if (onCreate) pop();
    return void 0;
  }
  return /* @__PURE__ */ jsxs(
    Form,
    {
      navigationTitle: "New Issue",
      description: `Opened by ${author}. Kept in the plugin's own storage.`,
      actions: /* @__PURE__ */ jsx(ActionPanel, { children: /* @__PURE__ */ jsx(Action.SubmitForm, { title: "Create Issue", onSubmit: submit }) }),
      children: [
        /* @__PURE__ */ jsx(Form.TextField, { id: "title", title: "Title", placeholder: "What is wrong?", required: true }),
        /* @__PURE__ */ jsx(Form.TextArea, { id: "body", title: "Description", placeholder: "Steps, expected, actual" }),
        /* @__PURE__ */ jsx(Form.Separator, {}),
        /* @__PURE__ */ jsxs(Form.Dropdown, { id: "label", title: "Label", defaultValue: "bug", children: [
          /* @__PURE__ */ jsx(Form.Dropdown.Section, { title: "Kind", children: LABELS.slice(0, 3).map((label) => /* @__PURE__ */ jsx(Form.Dropdown.Item, { value: label, title: label }, label)) }),
          /* @__PURE__ */ jsx(Form.Dropdown.Section, { title: "Area", children: LABELS.slice(3).map((label) => /* @__PURE__ */ jsx(Form.Dropdown.Item, { value: label, title: label }, label)) })
        ] }),
        /* @__PURE__ */ jsxs(Form.Dropdown, { id: "priority", title: "Priority", defaultValue: "normal", children: [
          /* @__PURE__ */ jsx(Form.Dropdown.Item, { value: "low", title: "Low" }),
          /* @__PURE__ */ jsx(Form.Dropdown.Item, { value: "normal", title: "Normal" })
        ] }),
        /* @__PURE__ */ jsx(Form.Checkbox, { id: "urgent", title: "Urgency", label: "Needs attention today" }),
        /* @__PURE__ */ jsx(Form.Description, { text: "Press \u2318\u21B5 to create the issue." })
      ]
    }
  );
}

// src/search-issues.tsx
import { jsx as jsx2, jsxs as jsxs2 } from "react/jsx-runtime";
function markdown(issue) {
  return `# ${issue.title}

${issue.body}`;
}
function Metadata({ issue }) {
  return /* @__PURE__ */ jsxs2(Detail.Metadata, { children: [
    /* @__PURE__ */ jsx2(Detail.Metadata.Label, { title: "State", text: issue.state === "open" ? "Open" : "Closed" }),
    /* @__PURE__ */ jsx2(Detail.Metadata.Label, { title: "Author", text: issue.author }),
    /* @__PURE__ */ jsx2(
      Detail.Metadata.Label,
      {
        title: "Priority",
        text: `${priorityIcon[issue.priority]} ${issue.priority}`
      }
    ),
    /* @__PURE__ */ jsx2(Detail.Metadata.TagList, { title: "Labels", children: issue.labels.map((label) => /* @__PURE__ */ jsx2(Detail.Metadata.TagList.Item, { text: label }, label)) }),
    /* @__PURE__ */ jsx2(Detail.Metadata.Separator, {}),
    /* @__PURE__ */ jsx2(
      Detail.Metadata.Link,
      {
        title: "Discussion",
        text: `#${issue.number}`,
        target: `https://example.com/issues/${issue.number}`
      }
    )
  ] });
}
function IssueDetail({ issue }) {
  return /* @__PURE__ */ jsx2(
    Detail,
    {
      navigationTitle: `Issue #${issue.number}`,
      markdown: markdown(issue),
      metadata: /* @__PURE__ */ jsx2(Metadata, { issue }),
      actions: /* @__PURE__ */ jsxs2(ActionPanel2, { children: [
        /* @__PURE__ */ jsx2(Action2.Copy, { title: "Copy Title", content: issue.title }),
        /* @__PURE__ */ jsx2(Action2.Pop, {})
      ] })
    }
  );
}
function SearchIssues() {
  const { showClosed } = usePreferences();
  const { data: issues = [], isLoading, mutate, revalidate } = usePromise(loadIssues);
  const [filter, setFilter] = useState("all");
  async function update(next) {
    mutate(next);
    await saveIssues(next);
  }
  async function toggle(issue) {
    const state = issue.state === "open" ? "closed" : "open";
    await update(
      issues.map((other) => other.number === issue.number ? { ...other, state } : other)
    );
    await showToast2({ title: `${state === "open" ? "Reopened" : "Closed"} #${issue.number}` });
  }
  async function remove(issue) {
    const sure = await confirmAlert({
      title: `Delete issue #${issue.number}?`,
      message: issue.title,
      primaryAction: { title: "Delete", style: "destructive" }
    });
    if (sure) await update(issues.filter((other) => other.number !== issue.number));
  }
  async function importSample() {
    const toast = await showToast2({ style: Toast2.Style.Animated, title: "Fetching issues\u2026" });
    try {
      const response = await fetch("https://jsonplaceholder.typicode.com/todos?_limit=3");
      const todos = await response.json();
      const first = Math.max(0, ...issues.map((issue) => issue.number)) + 1;
      await update([
        ...issues,
        ...todos.map((todo, index) => ({
          number: first + index,
          title: todo.title,
          body: "Imported from the sample server.",
          author: "Server",
          labels: ["imported"],
          state: todo.completed ? "closed" : "open",
          priority: "normal",
          created: (/* @__PURE__ */ new Date()).toISOString()
        }))
      ]);
      toast.style = Toast2.Style.Success;
      toast.title = `Imported ${todos.length} issues`;
    } catch (error) {
      toast.style = Toast2.Style.Failure;
      toast.title = `Could not fetch: ${error.message}`;
    }
  }
  const shown = issues.filter(
    (issue) => (showClosed || issue.state === "open") && (filter === "all" || issue.labels.includes(filter))
  );
  const labels = [...new Set(issues.flatMap((issue) => issue.labels))].sort();
  return /* @__PURE__ */ jsxs2(
    List,
    {
      isLoading,
      isShowingDetail: true,
      searchBarPlaceholder: "Search issues",
      searchBarAccessory: /* @__PURE__ */ jsxs2(List.Dropdown, { tooltip: "Label", value: filter, onChange: setFilter, children: [
        /* @__PURE__ */ jsx2(List.Dropdown.Item, { value: "all", title: "All Labels" }),
        /* @__PURE__ */ jsx2(List.Dropdown.Section, { title: "Labels", children: labels.map((label) => /* @__PURE__ */ jsx2(List.Dropdown.Item, { value: label, title: label }, label)) })
      ] }),
      children: [
        ["open", "closed"].map((state) => /* @__PURE__ */ jsx2(List.Section, { title: state === "open" ? "Open" : "Closed", children: shown.filter((issue) => issue.state === state).map((issue) => /* @__PURE__ */ jsx2(
          List.Item,
          {
            id: String(issue.number),
            title: issue.title,
            subtitle: `#${issue.number}`,
            icon: priorityIcon[issue.priority],
            keywords: [...issue.labels, issue.author],
            accessories: [
              { tag: issue.labels[0] ?? "none" },
              { date: new Date(issue.created) }
            ],
            detail: /* @__PURE__ */ jsx2(
              List.Item.Detail,
              {
                markdown: markdown(issue),
                metadata: /* @__PURE__ */ jsx2(Metadata, { issue })
              }
            ),
            actions: /* @__PURE__ */ jsxs2(ActionPanel2, { children: [
              /* @__PURE__ */ jsx2(Action2.Push, { title: "Open Issue", target: /* @__PURE__ */ jsx2(IssueDetail, { issue }) }),
              /* @__PURE__ */ jsx2(
                Action2,
                {
                  title: issue.state === "open" ? "Close Issue" : "Reopen Issue",
                  shortcut: "mod+shift+x",
                  onAction: () => toggle(issue)
                }
              ),
              /* @__PURE__ */ jsx2(Action2.Copy, { title: "Copy Title", content: issue.title, shortcut: "mod+c" }),
              /* @__PURE__ */ jsx2(
                Action2.OpenUrl,
                {
                  title: "Open Discussion",
                  url: `https://example.com/issues/${issue.number}`
                }
              ),
              /* @__PURE__ */ jsx2(
                Action2.Push,
                {
                  title: "New Issue",
                  shortcut: "mod+n",
                  target: /* @__PURE__ */ jsx2(IssueForm, { onCreate: revalidate })
                }
              ),
              /* @__PURE__ */ jsx2(Action2, { title: "Import Sample Issues", onAction: importSample }),
              /* @__PURE__ */ jsx2(
                Action2,
                {
                  title: "Delete Issue",
                  style: "destructive",
                  shortcut: "ctrl+x",
                  onAction: () => remove(issue)
                }
              )
            ] })
          },
          issue.number
        )) }, state)),
        /* @__PURE__ */ jsx2(List.EmptyView, { title: "No issues", description: "Create one with \u2318N", icon: "\u{1F389}" })
      ]
    }
  );
}
export {
  SearchIssues as default
};
