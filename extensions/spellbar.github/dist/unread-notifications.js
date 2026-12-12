// Built from src/ by @spellbar/cli; do not edit.

// src/unread-notifications.ts
import { LocalStorage, updateCommandMetadata } from "@spellbar/api";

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

// src/unread-notifications.ts
async function UnreadNotifications() {
  const unread = await notifications(false);
  const count = unread.filter((notification) => notification.unread).length;
  await LocalStorage.setItem("unread-count", count);
  await updateCommandMetadata({
    subtitle: count === 0 ? "No unread notifications" : `${count} unread`
  });
}
export {
  UnreadNotifications as default
};
