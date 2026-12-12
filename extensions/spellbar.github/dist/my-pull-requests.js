// Built from src/ by @spellbar/cli; do not edit.

// src/my-pull-requests.tsx
import { List as List2, usePromise } from "@spellbar/api";
import { useState } from "react";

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
var PULL_REQUEST_FILTERS = {
  created: { title: "Created by Me", query: "author:@me" },
  review: { title: "Review Requested", query: "review-requested:@me" },
  assigned: { title: "Assigned to Me", query: "assignee:@me" },
  mentioned: { title: "Mentioning Me", query: "mentions:@me" }
};
async function myPullRequests(filter) {
  const q = `is:pr is:open archived:false ${PULL_REQUEST_FILTERS[filter].query}`;
  const answer = await github(
    `/search/issues${query({ q, sort: "updated", per_page: PAGE_SIZE })}`
  );
  return answer.items;
}

// src/issue-list.tsx
import { Action, ActionPanel, List } from "@spellbar/api";

// src/format.ts
function repositoryName(issue) {
  return issue.repository_url.replace(/^https:\/\/api\.github\.com\/repos\//, "");
}
function age(iso, now = Date.now()) {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "";
  const minutes = Math.max(0, Math.round((now - then) / 6e4));
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.round(hours / 24);
  if (days < 7) return `${days}d`;
  if (days < 60) return `${Math.round(days / 7)}w`;
  return new Date(then).toISOString().slice(0, 10);
}
function issueIcon(issue) {
  if (issue.pull_request) return issue.draft ? "📝" : "🔀";
  return issue.state === "open" ? "🟢" : "🟣";
}
function issueMarkdown(issue) {
  const body = issue.body?.trim() || "_No description._";
  return `## ${issue.title}

${body}`;
}
function plural(count, one) {
  return `${count} ${one}${count === 1 ? "" : "s"}`;
}

// src/issue-list.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function IssueDetail({ issue }) {
  return /* @__PURE__ */ jsx(
    List.Item.Detail,
    {
      markdown: issueMarkdown(issue),
      metadata: /* @__PURE__ */ jsxs(List.Item.Detail.Metadata, { children: [
        /* @__PURE__ */ jsx(List.Item.Detail.Metadata.Label, { title: "Repository", text: repositoryName(issue) }),
        /* @__PURE__ */ jsx(List.Item.Detail.Metadata.Label, { title: "Author", text: issue.user?.login ?? "ghost" }),
        /* @__PURE__ */ jsx(List.Item.Detail.Metadata.Label, { title: "Comments", text: String(issue.comments) }),
        /* @__PURE__ */ jsx(
          List.Item.Detail.Metadata.Label,
          {
            title: "Updated",
            text: new Date(issue.updated_at).toLocaleString()
          }
        ),
        issue.labels.length > 0 ? /* @__PURE__ */ jsx(List.Item.Detail.Metadata.TagList, { title: "Labels", children: issue.labels.map((label) => /* @__PURE__ */ jsx(List.Item.Detail.Metadata.TagList.Item, { text: label.name }, label.name)) }) : null,
        /* @__PURE__ */ jsx(List.Item.Detail.Metadata.Separator, {}),
        /* @__PURE__ */ jsx(
          List.Item.Detail.Metadata.Link,
          {
            title: "On GitHub",
            text: `${repositoryName(issue)}#${issue.number}`,
            target: issue.html_url
          }
        )
      ] })
    }
  );
}
function IssueList({
  issues,
  isLoading,
  error,
  noun,
  navigationTitle,
  searchBarAccessory,
  showRepository = true,
  onReload
}) {
  const reload = /* @__PURE__ */ jsx(Action, { title: "Reload", icon: { glyph: "refresh" }, shortcut: "mod+r", onAction: onReload });
  return /* @__PURE__ */ jsxs(
    List,
    {
      isLoading,
      isShowingDetail: issues.length > 0,
      searchBarPlaceholder: `Filter ${noun}`,
      searchBarAccessory,
      ...navigationTitle ? { navigationTitle } : {},
      children: [
        error && !isLoading ? /* @__PURE__ */ jsx(
          List.EmptyView,
          {
            icon: { glyph: "warning" },
            title: `Could not load the ${noun}`,
            description: error.message,
            actions: /* @__PURE__ */ jsx(ActionPanel, { children: reload })
          }
        ) : /* @__PURE__ */ jsx(
          List.EmptyView,
          {
            icon: { glyph: "list-checks" },
            title: `No open ${noun}`,
            actions: /* @__PURE__ */ jsx(ActionPanel, { children: reload })
          }
        ),
        issues.map((issue) => {
          const repository = repositoryName(issue);
          return /* @__PURE__ */ jsx(
            List.Item,
            {
              id: String(issue.id),
              title: issue.title,
              subtitle: showRepository ? `${repository}#${issue.number}` : `#${issue.number}`,
              icon: issueIcon(issue),
              keywords: [
                repository,
                String(issue.number),
                ...issue.labels.map((label) => label.name)
              ],
              accessories: [
                ...issue.comments > 0 ? [{ text: `💬 ${issue.comments}`, tooltip: plural(issue.comments, "comment") }] : [],
                { text: age(issue.updated_at), tooltip: `Updated ${issue.updated_at}` }
              ],
              detail: /* @__PURE__ */ jsx(IssueDetail, { issue }),
              actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
                /* @__PURE__ */ jsx(Action.OpenUrl, { url: issue.html_url }),
                /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Link", content: issue.html_url, shortcut: "mod+shift+c" }),
                /* @__PURE__ */ jsx(
                  Action.Copy,
                  {
                    title: "Copy Reference",
                    content: `${repository}#${issue.number}`,
                    shortcut: "mod+shift+r"
                  }
                ),
                /* @__PURE__ */ jsx(ActionPanel.Section, { children: reload })
              ] })
            },
            issue.id
          );
        })
      ]
    }
  );
}

// src/my-pull-requests.tsx
import { jsx as jsx2 } from "react/jsx-runtime";
function MyPullRequests() {
  const [filter, setFilter] = useState("created");
  const { data = [], isLoading, error, revalidate } = usePromise(myPullRequests, [filter]);
  return /* @__PURE__ */ jsx2(
    IssueList,
    {
      issues: data,
      isLoading,
      error,
      noun: "pull requests",
      onReload: revalidate,
      searchBarAccessory: /* @__PURE__ */ jsx2(
        List2.Dropdown,
        {
          tooltip: "Pull requests",
          value: filter,
          onChange: (value) => setFilter(value),
          children: Object.entries(PULL_REQUEST_FILTERS).map(([value, option]) => /* @__PURE__ */ jsx2(List2.Dropdown.Item, { value, title: option.title }, value))
        }
      )
    }
  );
}
export {
  MyPullRequests as default
};
