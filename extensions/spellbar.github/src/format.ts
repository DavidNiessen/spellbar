// Turning API objects into what the bar shows: names, links and short times.
import type { Issue, Notification } from "./github";

/** `owner/repo` from an issue's `repository_url`. */
export function repositoryName(issue: Pick<Issue, "repository_url">): string {
  return issue.repository_url.replace(/^https:\/\/api\.github\.com\/repos\//, "");
}

/**
 * The web page of a notification's subject. The API names its API URL; issues, pull
 * requests, commits and releases map to their pages, anything else to the repository.
 */
export function notificationUrl(notification: Notification): string {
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

/** "now", "5m", "3h", "2d", "4w", or the date for older times. */
export function age(iso: string, now = Date.now()): string {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "";
  const minutes = Math.max(0, Math.round((now - then) / 60_000));
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.round(hours / 24);
  if (days < 7) return `${days}d`;
  if (days < 60) return `${Math.round(days / 7)}w`;
  return new Date(then).toISOString().slice(0, 10);
}

/** Why GitHub notified, in words. */
export function reasonText(reason: string): string {
  const reasons: Record<string, string> = {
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
    team_mention: "Team mentioned",
  };
  return reasons[reason] ?? reason.replaceAll("_", " ");
}

/** The emoji of a notification's subject. */
export function subjectIcon(type: string): string {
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

/** The emoji of an issue or pull request by its state. */
export function issueIcon(issue: Pick<Issue, "pull_request" | "draft" | "state">): string {
  if (issue.pull_request) return issue.draft ? "📝" : "🔀";
  return issue.state === "open" ? "🟢" : "🟣";
}

/** The issue's text for the detail pane, with GitHub's Markdown left as it is. */
export function issueMarkdown(issue: Issue): string {
  const body = issue.body?.trim() || "_No description._";
  return `## ${issue.title}\n\n${body}`;
}

/** "1 comment", "3 comments". */
export function plural(count: number, one: string): string {
  return `${count} ${one}${count === 1 ? "" : "s"}`;
}
