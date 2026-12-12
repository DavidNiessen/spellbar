// Built from src/ by @spellbar/cli; do not edit.

// src/my-repositories.tsx
import { Action as Action3, ActionPanel as ActionPanel3, List as List3, usePromise as usePromise2 } from "@spellbar/api";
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
function repositories(type, page) {
  const filter = type === "all" ? {} : { type };
  return github(
    `/user/repos${query({ sort: "pushed", per_page: PAGE_SIZE, page, ...filter })}`
  );
}
async function repositoryIssues(fullName, pulls) {
  if (pulls) {
    const q = `repo:${fullName} is:pr is:open`;
    const answer = await github(
      `/search/issues${query({ q, sort: "updated", per_page: PAGE_SIZE })}`
    );
    return answer.items;
  }
  const issues = await github(
    `/repos/${fullName}/issues${query({ state: "open", sort: "updated", per_page: PAGE_SIZE })}`
  );
  return issues.filter((issue) => !issue.pull_request);
}

// src/repository-list.tsx
import { Action as Action2, ActionPanel as ActionPanel2, List as List2 } from "@spellbar/api";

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

// src/repository-issues.tsx
import { usePromise } from "@spellbar/api";

// src/issue-list.tsx
import { Action, ActionPanel, List } from "@spellbar/api";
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

// src/repository-issues.tsx
import { jsx as jsx2 } from "react/jsx-runtime";
function RepositoryIssues({ repository, pulls }) {
  const {
    data = [],
    isLoading,
    error,
    revalidate
  } = usePromise(repositoryIssues, [repository, pulls]);
  return /* @__PURE__ */ jsx2(
    IssueList,
    {
      issues: data,
      isLoading,
      error,
      noun: pulls ? "pull requests" : "issues",
      navigationTitle: `${repository} · ${pulls ? "Pull Requests" : "Issues"}`,
      showRepository: false,
      onReload: revalidate
    }
  );
}

// src/repository-list.tsx
import { jsx as jsx3, jsxs as jsxs2 } from "react/jsx-runtime";
function RepositoryDetail({ repository }) {
  const flags = [
    repository.private ? "Private" : "Public",
    repository.fork ? "Fork" : null,
    repository.archived ? "Archived" : null
  ].filter((flag) => flag !== null);
  return /* @__PURE__ */ jsx3(
    List2.Item.Detail,
    {
      markdown: `## ${repository.full_name}

${repository.description ?? "_No description._"}`,
      metadata: /* @__PURE__ */ jsxs2(List2.Item.Detail.Metadata, { children: [
        /* @__PURE__ */ jsx3(
          List2.Item.Detail.Metadata.Label,
          {
            title: "Stars",
            text: `★ ${repository.stargazers_count}`
          }
        ),
        /* @__PURE__ */ jsx3(List2.Item.Detail.Metadata.Label, { title: "Forks", text: String(repository.forks_count) }),
        /* @__PURE__ */ jsx3(
          List2.Item.Detail.Metadata.Label,
          {
            title: "Open Issues",
            text: String(repository.open_issues_count)
          }
        ),
        /* @__PURE__ */ jsx3(List2.Item.Detail.Metadata.Label, { title: "Language", text: repository.language ?? "—" }),
        /* @__PURE__ */ jsx3(
          List2.Item.Detail.Metadata.Label,
          {
            title: "Default Branch",
            text: repository.default_branch
          }
        ),
        /* @__PURE__ */ jsx3(List2.Item.Detail.Metadata.TagList, { title: "Visibility", children: flags.map((flag) => /* @__PURE__ */ jsx3(List2.Item.Detail.Metadata.TagList.Item, { text: flag }, flag)) }),
        /* @__PURE__ */ jsx3(List2.Item.Detail.Metadata.Separator, {}),
        /* @__PURE__ */ jsx3(
          List2.Item.Detail.Metadata.Link,
          {
            title: "On GitHub",
            text: repository.full_name,
            target: repository.html_url
          }
        )
      ] })
    }
  );
}
function RepositoryItem({ repository }) {
  return /* @__PURE__ */ jsx3(
    List2.Item,
    {
      id: String(repository.id),
      title: repository.full_name,
      subtitle: repository.description ?? "",
      icon: repository.private ? "🔒" : "📦",
      keywords: [repository.name, repository.owner.login, repository.language ?? ""],
      accessories: [
        { text: `★ ${repository.stargazers_count}`, tooltip: "Stars" },
        ...repository.pushed_at ? [{ text: age(repository.pushed_at), tooltip: `Last push ${repository.pushed_at}` }] : []
      ],
      detail: /* @__PURE__ */ jsx3(RepositoryDetail, { repository }),
      actions: /* @__PURE__ */ jsxs2(ActionPanel2, { children: [
        /* @__PURE__ */ jsx3(Action2.OpenUrl, { url: repository.html_url }),
        /* @__PURE__ */ jsx3(
          Action2.Push,
          {
            title: "Show Issues",
            icon: { glyph: "list-checks" },
            shortcut: "mod+i",
            target: /* @__PURE__ */ jsx3(RepositoryIssues, { repository: repository.full_name, pulls: false })
          }
        ),
        /* @__PURE__ */ jsx3(
          Action2.Push,
          {
            title: "Show Pull Requests",
            icon: { glyph: "git-branch" },
            shortcut: "mod+p",
            target: /* @__PURE__ */ jsx3(RepositoryIssues, { repository: repository.full_name, pulls: true })
          }
        ),
        /* @__PURE__ */ jsxs2(ActionPanel2.Section, { title: "Copy", children: [
          /* @__PURE__ */ jsx3(
            Action2.Copy,
            {
              title: "Copy Clone URL",
              content: repository.clone_url,
              shortcut: "mod+shift+c"
            }
          ),
          /* @__PURE__ */ jsx3(Action2.Copy, { title: "Copy SSH URL", content: repository.ssh_url }),
          /* @__PURE__ */ jsx3(Action2.Copy, { title: "Copy Name", content: repository.full_name })
        ] }),
        /* @__PURE__ */ jsxs2(ActionPanel2.Section, { children: [
          /* @__PURE__ */ jsx3(Action2.OpenUrl, { title: "Open Issues in Browser", url: `${repository.html_url}/issues` }),
          /* @__PURE__ */ jsx3(
            Action2.OpenUrl,
            {
              title: "Open Actions in Browser",
              url: `${repository.html_url}/actions`
            }
          )
        ] })
      ] })
    }
  );
}

// src/my-repositories.tsx
import { jsx as jsx4, jsxs as jsxs3 } from "react/jsx-runtime";
var TYPES = [
  { value: "all", title: "All Repositories" },
  { value: "owner", title: "Owned by Me" },
  { value: "member", title: "Member Of" },
  { value: "private", title: "Private" },
  { value: "public", title: "Public" }
];
async function load(type, pages) {
  const rows = [];
  let more = true;
  for (let page = 1; page <= pages && more; page++) {
    const batch = await repositories(type, page);
    rows.push(...batch);
    more = batch.length === PAGE_SIZE;
  }
  return { rows, more };
}
function MyRepositories() {
  const [type, setType] = useState("all");
  const [pages, setPages] = useState(1);
  const { data, isLoading, error, revalidate } = usePromise2(load, [type, pages]);
  const rows = data?.rows ?? [];
  const reload = /* @__PURE__ */ jsx4(Action3, { title: "Reload", icon: { glyph: "refresh" }, shortcut: "mod+r", onAction: revalidate });
  return /* @__PURE__ */ jsxs3(
    List3,
    {
      isLoading,
      isShowingDetail: rows.length > 0,
      searchBarPlaceholder: "Filter repositories",
      pagination: {
        hasMore: data?.more ?? false,
        pageSize: PAGE_SIZE,
        onLoadMore: () => setPages((count) => count + 1)
      },
      searchBarAccessory: /* @__PURE__ */ jsx4(
        List3.Dropdown,
        {
          tooltip: "Repositories",
          value: type,
          onChange: (value) => {
            setType(value);
            setPages(1);
          },
          children: TYPES.map((option) => /* @__PURE__ */ jsx4(List3.Dropdown.Item, { value: option.value, title: option.title }, option.value))
        }
      ),
      children: [
        /* @__PURE__ */ jsx4(
          List3.EmptyView,
          {
            icon: { glyph: error ? "warning" : "package" },
            title: error ? "Could not load your repositories" : "No repositories",
            ...error ? { description: error.message } : {},
            actions: /* @__PURE__ */ jsx4(ActionPanel3, { children: reload })
          }
        ),
        rows.map((repository) => /* @__PURE__ */ jsx4(RepositoryItem, { repository }, repository.id))
      ]
    }
  );
}
export {
  MyRepositories as default
};
