// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit.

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

// src/create-issue.tsx
import { jsx as jsx2 } from "react/jsx-runtime";
function CreateIssue() {
  return /* @__PURE__ */ jsx2(IssueForm, {});
}
export {
  CreateIssue as default
};
