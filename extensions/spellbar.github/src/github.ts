// The GitHub REST API, as far as this plugin uses it. Every request goes to api.github.com,
// the only host the manifest's network capability lists, with the user's token.
import { fetch, getPreferenceValues, type Response } from "@spellbar/api";

export interface Preferences {
  token: string;
}

export interface User {
  login: string;
}

export interface Repository {
  id: number;
  name: string;
  full_name: string;
  owner: User;
  description: string | null;
  html_url: string;
  clone_url: string;
  ssh_url: string;
  stargazers_count: number;
  forks_count: number;
  open_issues_count: number;
  language: string | null;
  private: boolean;
  fork: boolean;
  archived: boolean;
  pushed_at: string | null;
  default_branch: string;
}

export interface Label {
  name: string;
}

export interface Issue {
  id: number;
  number: number;
  title: string;
  state: "open" | "closed";
  html_url: string;
  user: User | null;
  labels: Label[];
  comments: number;
  created_at: string;
  updated_at: string;
  body: string | null;
  repository_url: string;
  /** Set on pull requests, which the issues endpoints list too. */
  pull_request?: { html_url: string };
  draft?: boolean;
}

export interface Notification {
  id: string;
  unread: boolean;
  reason: string;
  updated_at: string;
  subject: { title: string; url: string | null; type: string };
  repository: { full_name: string; html_url: string };
}

/** A request GitHub refused, with a message for people. */
export class GitHubError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
    this.name = "GitHubError";
  }
}

/** What went wrong, in words, from a failed response. */
async function failure(response: Response): Promise<string> {
  let detail = "";
  try {
    detail = ((await response.json()) as { message?: string }).message ?? "";
  } catch {
    // Not JSON: the status says enough.
  }
  switch (response.status) {
    case 401:
      return "GitHub refused the token. Set a valid one in Settings › Extensions › GitHub.";
    case 403:
    case 429: {
      if (response.headers.get("x-ratelimit-remaining") === "0") {
        const reset = Number(response.headers.get("x-ratelimit-reset")) * 1000;
        const at = Number.isFinite(reset) && reset > 0 ? new Date(reset) : null;
        const time = at
          ? ` until ${String(at.getHours()).padStart(2, "0")}:${String(at.getMinutes()).padStart(2, "0")}`
          : "";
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

/** `?a=1&b=2`, encoded. */
export function query(params: Record<string, string | number | boolean>): string {
  return `?${Object.entries(params)
    .map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(String(value))}`)
    .join("&")}`;
}

/** Calls the API at `path` (with its query) and returns the parsed answer. */
export async function github<T>(
  path: string,
  init: { method?: "GET" | "POST" | "PATCH" | "PUT"; body?: unknown } = {},
): Promise<T> {
  const { token } = getPreferenceValues<Preferences>();
  const response = await fetch(`https://api.github.com${path}`, {
    method: init.method ?? "GET",
    headers: {
      Accept: "application/vnd.github+json",
      Authorization: `Bearer ${token}`,
      "X-GitHub-Api-Version": "2022-11-28",
      ...(init.body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    ...(init.body === undefined ? {} : { body: JSON.stringify(init.body) }),
  });
  if (!response.ok) throw new GitHubError(await failure(response), response.status);
  if (response.status === 204 || response.status === 205) return undefined as T;
  const text = await response.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

/** A page of a list endpoint. */
export const PAGE_SIZE = 30;

/** The repositories the user owns, collaborates on or reaches through an organization. */
export function repositories(type: string, page: number): Promise<Repository[]> {
  // Without a type GitHub lists every affiliation: owned, collaborator and organization.
  const filter = type === "all" ? {} : { type };
  return github<Repository[]>(
    `/user/repos${query({ sort: "pushed", per_page: PAGE_SIZE, page, ...filter })}`,
  );
}

/** Repositories matching `text`, best match first. */
export async function searchRepositories(text: string): Promise<Repository[]> {
  const answer = await github<{ items: Repository[] }>(
    `/search/repositories${query({ q: text, per_page: PAGE_SIZE })}`,
  );
  return answer.items;
}

/** The user's open issues across repositories: assigned, created, mentioned or subscribed. */
export async function myIssues(filter: string): Promise<Issue[]> {
  const issues = await github<Issue[]>(
    `/issues${query({ filter, state: "open", sort: "updated", per_page: PAGE_SIZE })}`,
  );
  return issues.filter((issue) => !issue.pull_request);
}

/** A repository's open issues (`pulls` false) or pull requests (`pulls` true). */
export async function repositoryIssues(fullName: string, pulls: boolean): Promise<Issue[]> {
  if (pulls) {
    const q = `repo:${fullName} is:pr is:open`;
    const answer = await github<{ items: Issue[] }>(
      `/search/issues${query({ q, sort: "updated", per_page: PAGE_SIZE })}`,
    );
    return answer.items;
  }
  const issues = await github<Issue[]>(
    `/repos/${fullName}/issues${query({ state: "open", sort: "updated", per_page: PAGE_SIZE })}`,
  );
  return issues.filter((issue) => !issue.pull_request);
}

/** The searches of "My Pull Requests", by the dropdown's values. */
export const PULL_REQUEST_FILTERS = {
  created: { title: "Created by Me", query: "author:@me" },
  review: { title: "Review Requested", query: "review-requested:@me" },
  assigned: { title: "Assigned to Me", query: "assignee:@me" },
  mentioned: { title: "Mentioning Me", query: "mentions:@me" },
} as const;

export type PullRequestFilter = keyof typeof PULL_REQUEST_FILTERS;

/** Open pull requests that involve the user in the way `filter` names. */
export async function myPullRequests(filter: PullRequestFilter): Promise<Issue[]> {
  const q = `is:pr is:open archived:false ${PULL_REQUEST_FILTERS[filter].query}`;
  const answer = await github<{ items: Issue[] }>(
    `/search/issues${query({ q, sort: "updated", per_page: PAGE_SIZE })}`,
  );
  return answer.items;
}

/** The user's notifications: unread ones, or `all` of the recent ones. */
export function notifications(all: boolean): Promise<Notification[]> {
  return github<Notification[]>(`/notifications${query({ all, per_page: 50 })}`);
}

/** Marks one notification thread as read. */
export async function markRead(id: string): Promise<void> {
  await github<void>(`/notifications/threads/${encodeURIComponent(id)}`, { method: "PATCH" });
}

/** Marks every notification as read. */
export async function markAllRead(): Promise<void> {
  await github<void>("/notifications", { method: "PUT", body: { read: true } });
}

/** Opens an issue in `fullName`; returns it. */
export function createIssue(fullName: string, title: string, body: string): Promise<Issue> {
  return github<Issue>(`/repos/${fullName}/issues`, {
    method: "POST",
    body: body ? { title, body } : { title },
  });
}
