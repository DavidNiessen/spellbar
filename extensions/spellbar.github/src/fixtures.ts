// Test data shaped like GitHub's answers, and a fake API for the mock host's `fetch`.
import type { MockRequest, MockResponse } from "@spellbar/api/testing";
import type { Issue, Notification, Repository } from "./github";

export function repository(
  id: number,
  fullName: string,
  extra: Partial<Repository> = {},
): Repository {
  const [owner = "octo", name = "repo"] = fullName.split("/");
  return {
    id,
    name,
    full_name: fullName,
    owner: { login: owner },
    description: `About ${name}`,
    html_url: `https://github.com/${fullName}`,
    clone_url: `https://github.com/${fullName}.git`,
    ssh_url: `git@github.com:${fullName}.git`,
    stargazers_count: id * 10,
    forks_count: id,
    open_issues_count: 2,
    language: "TypeScript",
    private: false,
    fork: false,
    archived: false,
    pushed_at: "2026-12-01T10:00:00Z",
    default_branch: "main",
    ...extra,
  };
}

export function issue(id: number, fullName: string, extra: Partial<Issue> = {}): Issue {
  return {
    id,
    number: id,
    title: `Issue ${id}`,
    state: "open",
    html_url: `https://github.com/${fullName}/issues/${id}`,
    user: { login: "ada" },
    labels: [{ name: "bug" }],
    comments: 1,
    created_at: "2026-11-30T10:00:00Z",
    updated_at: "2026-12-01T10:00:00Z",
    body: "It broke.",
    repository_url: `https://api.github.com/repos/${fullName}`,
    ...extra,
  };
}

export function notification(
  id: string,
  fullName: string,
  extra: Partial<Notification> = {},
): Notification {
  return {
    id,
    unread: true,
    reason: "mention",
    updated_at: "2026-12-01T10:00:00Z",
    subject: {
      title: `Notification ${id}`,
      url: `https://api.github.com/repos/${fullName}/issues/${id}`,
      type: "Issue",
    },
    repository: { full_name: fullName, html_url: `https://github.com/${fullName}` },
    ...extra,
  };
}

/** Answers by `METHOD path` (path without the query); records every request. */
export function fakeGitHub(
  routes: Record<string, MockResponse | ((request: MockRequest) => MockResponse)>,
): (request: MockRequest) => MockResponse {
  return (request) => {
    const [, host, path] = /^https:\/\/([^/]+)([^?]*)/.exec(request.url) ?? [];
    if (host !== "api.github.com") return { status: 599, body: "wrong host" };
    if (request.headers.authorization !== "Bearer secret") return { status: 401, body: {} };
    const route = routes[`${request.method} ${path}`];
    if (!route) return { status: 404, body: { message: "Not Found" } };
    return typeof route === "function" ? route(request) : route;
  };
}

export const preferences = { token: "secret" };
