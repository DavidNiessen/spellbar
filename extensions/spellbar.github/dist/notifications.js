// Built from src/ by @spellbar/cli; do not edit.

// src/notifications.tsx
import { Action, ActionPanel, List, open, showToast, Toast, usePromise } from "@spellbar/api";
import { useState } from "react";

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
function reasonText(reason) {
  const reasons = {
    assign: "Assigned",
    author: "Author",
    comment: "Commented",
    ci_activity: "CI activity",
    invitation: "Invited",
    manual: "Subscribed",
    mention: "Mentioned",
    review_requested: "Review requested",
    security_alert: "Security alert",
    state_change: "State changed",
    subscribed: "Watching",
    team_mention: "Team mentioned"
  };
  return reasons[reason] ?? reason.replaceAll("_", " ");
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
async function markRead(id) {
  await github(`/notifications/threads/${encodeURIComponent(id)}`, { method: "PATCH" });
}
async function markAllRead() {
  await github("/notifications", { method: "PUT", body: { read: true } });
}

// src/notifications.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function byRepository(list) {
  const groups = /* @__PURE__ */ new Map();
  for (const notification of list) {
    const name = notification.repository.full_name;
    groups.set(name, [...groups.get(name) ?? [], notification]);
  }
  return [...groups];
}
function Notifications() {
  const [show, setShow] = useState("unread");
  const {
    data = [],
    isLoading,
    error,
    mutate,
    revalidate
  } = usePromise(notifications, [show === "all"]);
  const markOne = async (notification) => {
    await markRead(notification.id);
    mutate(
      show === "all" ? data.map((other) => other.id === notification.id ? { ...other, unread: false } : other) : data.filter((other) => other.id !== notification.id)
    );
  };
  const openAndMark = async (notification) => {
    await open(notificationUrl(notification));
    if (notification.unread) await markOne(notification);
  };
  const markEverything = async () => {
    const toast = await showToast({ style: Toast.Style.Animated, title: "Marking all as read…" });
    try {
      await markAllRead();
      mutate(show === "all" ? data.map((other) => ({ ...other, unread: false })) : []);
      toast.style = Toast.Style.Success;
      toast.title = "All notifications marked as read";
    } catch (failure2) {
      toast.style = Toast.Style.Failure;
      toast.title = "Could not mark them as read";
      toast.message = failure2.message;
    }
  };
  const reload = /* @__PURE__ */ jsx(Action, { title: "Reload", icon: { glyph: "refresh" }, shortcut: "mod+r", onAction: revalidate });
  return /* @__PURE__ */ jsxs(
    List,
    {
      isLoading,
      searchBarPlaceholder: "Filter notifications",
      searchBarAccessory: /* @__PURE__ */ jsxs(List.Dropdown, { tooltip: "Notifications", value: show, onChange: setShow, children: [
        /* @__PURE__ */ jsx(List.Dropdown.Item, { value: "unread", title: "Unread" }),
        /* @__PURE__ */ jsx(List.Dropdown.Item, { value: "all", title: "All Recent" })
      ] }),
      children: [
        /* @__PURE__ */ jsx(
          List.EmptyView,
          {
            icon: { glyph: error ? "warning" : "bell" },
            title: error ? "Could not load your notifications" : "You're all caught up",
            ...error ? { description: error.message } : {},
            actions: /* @__PURE__ */ jsx(ActionPanel, { children: reload })
          }
        ),
        byRepository(data).map(([repository, items]) => /* @__PURE__ */ jsx(List.Section, { title: repository, subtitle: String(items.length), children: items.map((notification) => /* @__PURE__ */ jsx(
          List.Item,
          {
            id: notification.id,
            title: notification.subject.title,
            subtitle: reasonText(notification.reason),
            icon: subjectIcon(notification.subject.type),
            keywords: [repository, notification.subject.type, notification.reason],
            accessories: [
              ...notification.unread ? [{ tag: "Unread" }] : [],
              { text: age(notification.updated_at), tooltip: notification.updated_at }
            ],
            actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
              /* @__PURE__ */ jsx(
                Action,
                {
                  title: "Open in Browser",
                  icon: { glyph: "globe" },
                  onAction: () => openAndMark(notification)
                }
              ),
              notification.unread ? /* @__PURE__ */ jsx(
                Action,
                {
                  title: "Mark as Read",
                  icon: { glyph: "eye" },
                  shortcut: "mod+enter",
                  onAction: () => markOne(notification)
                }
              ) : null,
              /* @__PURE__ */ jsx(
                Action.Copy,
                {
                  title: "Copy Link",
                  content: notificationUrl(notification),
                  shortcut: "mod+shift+c"
                }
              ),
              /* @__PURE__ */ jsxs(ActionPanel.Section, { children: [
                /* @__PURE__ */ jsx(
                  Action,
                  {
                    title: "Mark All as Read",
                    icon: { glyph: "list-checks" },
                    shortcut: "mod+shift+a",
                    onAction: markEverything
                  }
                ),
                reload
              ] })
            ] })
          },
          notification.id
        )) }, repository))
      ]
    }
  );
}
export {
  byRepository,
  Notifications as default
};
