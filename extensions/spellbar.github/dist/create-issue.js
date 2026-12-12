// Built from src/ by @spellbar/cli; do not edit.

// src/create-issue.tsx
import {
  Action,
  ActionPanel,
  closeBar,
  Form,
  open,
  showHud,
  usePromise
} from "@spellbar/api";

// src/github.ts
import { fetch, getPreferenceValues } from "@spellbar/api";
var GitHubError = class extends Error {
  constructor(message, status) {
    super(message);
    this.status = status;
    this.name = "GitHubError";
  }
  status;
};
async function failure(response) {
  let detail = "";
  try {
    detail = (await response.json()).message ?? "";
  } catch {
  }
  switch (response.status) {
    case 401:
      return "GitHub refused the token. Set a valid one in Settings › Extensions › GitHub.";
    case 403:
    case 429: {
      if (response.headers.get("x-ratelimit-remaining") === "0") {
        const reset = Number(response.headers.get("x-ratelimit-reset")) * 1e3;
        const at = Number.isFinite(reset) && reset > 0 ? new Date(reset) : null;
        const time = at ? ` until ${String(at.getHours()).padStart(2, "0")}:${String(at.getMinutes()).padStart(2, "0")}` : "";
        return `GitHub's rate limit is used up${time}.`;
      }
      return detail || "The token may not do this: it needs the repo and notifications scopes.";
    }
    case 404:
      return "Not found, or the token cannot see it.";
    case 422:
      return detail ? `GitHub did not accept it: ${detail}` : "GitHub did not accept it.";
    default:
      return detail || `GitHub answered ${response.status}.`;
  }
}
function query(params) {
  return `?${Object.entries(params).map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(String(value))}`).join("&")}`;
}
async function github(path, init = {}) {
  const { token } = getPreferenceValues();
  const response = await fetch(`https://api.github.com${path}`, {
    method: init.method ?? "GET",
    headers: {
      Accept: "application/vnd.github+json",
      Authorization: `Bearer ${token}`,
      "X-GitHub-Api-Version": "2022-11-28",
      ...init.body === void 0 ? {} : { "Content-Type": "application/json" }
    },
    ...init.body === void 0 ? {} : { body: JSON.stringify(init.body) }
  });
  if (!response.ok) throw new GitHubError(await failure(response), response.status);
  if (response.status === 204 || response.status === 205) return void 0;
  const text = await response.text();
  return text ? JSON.parse(text) : void 0;
}
var PAGE_SIZE = 30;
function repositories(type, page) {
  const filter = type === "all" ? {} : { type };
  return github(
    `/user/repos${query({ sort: "pushed", per_page: PAGE_SIZE, page, ...filter })}`
  );
}
function createIssue(fullName, title, body) {
  return github(`/repos/${fullName}/issues`, {
    method: "POST",
    body: body ? { title, body } : { title }
  });
}

// src/create-issue.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function validate(values) {
  const errors = {};
  if (typeof values.repository !== "string" || !values.repository.includes("/")) {
    errors.repository = "Choose a repository";
  }
  if (typeof values.title !== "string" || values.title.trim() === "") {
    errors.title = "An issue needs a title";
  } else if (values.title.length > 256) {
    errors.title = "Titles stay under 256 characters";
  }
  return Object.keys(errors).length > 0 ? errors : null;
}
function CreateIssue() {
  const { data: repos = [], isLoading } = usePromise(repositories, ["all", 1]);
  const writable = repos.filter((repository) => !repository.archived);
  const submit = async (values) => {
    const errors = validate(values);
    if (errors) return { errors };
    const repository = String(values.repository);
    try {
      const issue = await createIssue(
        repository,
        String(values.title).trim(),
        String(values.body ?? "").trim()
      );
      if (values.openAfter === true) await open(issue.html_url);
      await showHud(`Created ${repository}#${issue.number}`);
      await closeBar();
      return null;
    } catch (failure2) {
      return { message: failure2.message };
    }
  };
  return /* @__PURE__ */ jsxs(
    Form,
    {
      isLoading,
      navigationTitle: "Create Issue",
      actions: /* @__PURE__ */ jsx(ActionPanel, { children: /* @__PURE__ */ jsx(Action.SubmitForm, { title: "Create Issue", onSubmit: submit }) }),
      children: [
        /* @__PURE__ */ jsx(Form.Dropdown, { id: "repository", title: "Repository", placeholder: "Choose a repository", required: true, children: writable.map((repository) => /* @__PURE__ */ jsx(
          Form.Dropdown.Item,
          {
            value: repository.full_name,
            title: repository.full_name
          },
          repository.id
        )) }),
        /* @__PURE__ */ jsx(Form.TextField, { id: "title", title: "Title", placeholder: "Something is broken", required: true }),
        /* @__PURE__ */ jsx(
          Form.TextArea,
          {
            id: "body",
            title: "Description",
            placeholder: "What happened, what you expected, and how to reproduce it (Markdown)"
          }
        ),
        /* @__PURE__ */ jsx(Form.Separator, {}),
        /* @__PURE__ */ jsx(Form.Checkbox, { id: "openAfter", label: "Open the issue in the browser", defaultValue: false })
      ]
    }
  );
}
export {
  CreateIssue as default,
  validate
};
