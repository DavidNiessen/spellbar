// Built from src/ by @spellbar/cli; do not edit.

// src/widgets/notifications.tsx
import { Action, ActionPanel, open, usePromise, Widget } from "@spellbar/api";

// src/format.ts
function notificationUrl(notification) {
  const repository = notification.repository.html_url;
  const url = notification.subject.url;
  if (notification.subject.type === "Discussion") return `${repository}/discussions`;
  if (!url) return repository;
  const match = /\/repos\/[^/]+\/[^/]+\/(issues|pulls|commits|releases)\/([^/?#]+)/.exec(url);
  if (!match) return repository;
  const [, kind, id] = match;
  switch (kind) {
    case "issues":
      return `${repository}/issues/${id}`;
    case "pulls":
      return `${repository}/pull/${id}`;
    case "commits":
      return `${repository}/commit/${id}`;
    default:
      return `${repository}/releases`;
  }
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
function subjectIcon(type) {
  switch (type) {
    case "PullRequest":
      return "🔀";
    case "Issue":
      return "🐞";
    case "Release":
      return "🏷️";
    case "Discussion":
      return "💬";
    case "Commit":
      return "📌";
    case "CheckSuite":
      return "⚙️";
    default:
      return "🔔";
  }
}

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
function notifications(all) {
  return github(`/notifications${query({ all, per_page: 50 })}`);
}

// src/widgets/notifications.tsx
import { jsx, jsxs } from "react/jsx-runtime";
var ROWS = { small: 0, medium: 3, large: 6 };
function NotificationsWidget({ size }) {
  const { data, error, revalidate } = usePromise(notifications, [false]);
  const actions = /* @__PURE__ */ jsxs(ActionPanel, { children: [
    /* @__PURE__ */ jsx(
      Action,
      {
        title: "Open Notifications",
        onAction: () => open("https://github.com/notifications")
      }
    ),
    /* @__PURE__ */ jsx(Action, { title: "Reload", onAction: revalidate })
  ] });
  if (error) {
    return /* @__PURE__ */ jsx(Widget, { title: "GitHub", actions, children: /* @__PURE__ */ jsx(Widget.Empty, { message: error.message, icon: { glyph: "warning" } }) });
  }
  const unread = (data ?? []).filter((notification) => notification.unread);
  if (size === "small") {
    return /* @__PURE__ */ jsx(Widget, { title: "GitHub", actions, children: /* @__PURE__ */ jsx(
      Widget.Stat,
      {
        value: data ? unread.length : "…",
        label: unread.length === 1 ? "unread notification" : "unread notifications",
        icon: { glyph: "bell" },
        tone: unread.length > 0 ? "accent" : "neutral"
      }
    ) });
  }
  return /* @__PURE__ */ jsx(Widget, { title: `GitHub · ${unread.length} unread`, actions, children: /* @__PURE__ */ jsx(Widget.List, { empty: data ? "You're all caught up" : "Loading…", children: unread.slice(0, ROWS[size]).map((notification) => /* @__PURE__ */ jsx(
    Widget.List.Item,
    {
      id: notification.id,
      title: notification.subject.title,
      subtitle: notification.repository.full_name,
      icon: subjectIcon(notification.subject.type),
      accessory: age(notification.updated_at),
      actions: /* @__PURE__ */ jsx(ActionPanel, { children: /* @__PURE__ */ jsx(
        Action,
        {
          title: "Open in Browser",
          onAction: () => open(notificationUrl(notification))
        }
      ) })
    },
    notification.id
  )) }) });
}
export {
  NotificationsWidget as default
};
