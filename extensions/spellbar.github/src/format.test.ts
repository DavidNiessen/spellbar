import { expect, test } from "vitest";
import { notification } from "./fixtures";
import { age, issueIcon, notificationUrl, reasonText, repositoryName } from "./format";

test("names the repository of an issue", () => {
  expect(repositoryName({ repository_url: "https://api.github.com/repos/octo/one" })).toBe(
    "octo/one",
  );
});

test("maps notification subjects to their pages", () => {
  const base = notification("7", "octo/one");
  expect(notificationUrl(base)).toBe("https://github.com/octo/one/issues/7");
  const pull = {
    ...base,
    subject: {
      ...base.subject,
      type: "PullRequest",
      url: "https://api.github.com/repos/octo/one/pulls/9",
    },
  };
  expect(notificationUrl(pull)).toBe("https://github.com/octo/one/pull/9");
  const commit = {
    ...base,
    subject: { ...base.subject, url: "https://api.github.com/repos/octo/one/commits/abc" },
  };
  expect(notificationUrl(commit)).toBe("https://github.com/octo/one/commit/abc");
  const release = {
    ...base,
    subject: { ...base.subject, url: "https://api.github.com/repos/octo/one/releases/1" },
  };
  expect(notificationUrl(release)).toBe("https://github.com/octo/one/releases");
  const discussion = { ...base, subject: { ...base.subject, type: "Discussion", url: null } };
  expect(notificationUrl(discussion)).toBe("https://github.com/octo/one/discussions");
  const other = { ...base, subject: { ...base.subject, type: "CheckSuite", url: null } };
  expect(notificationUrl(other)).toBe("https://github.com/octo/one");
});

test("shows short ages", () => {
  const now = Date.parse("2026-12-10T12:00:00Z");
  expect(age("2026-12-10T11:59:50Z", now)).toBe("now");
  expect(age("2026-12-10T11:15:00Z", now)).toBe("45m");
  expect(age("2026-12-10T07:00:00Z", now)).toBe("5h");
  expect(age("2026-12-07T12:00:00Z", now)).toBe("3d");
  expect(age("2026-11-12T12:00:00Z", now)).toBe("4w");
  expect(age("2025-01-02T12:00:00Z", now)).toBe("2025-01-02");
  expect(age("not a date", now)).toBe("");
});

test("words and icons", () => {
  expect(reasonText("review_requested")).toBe("Review requested");
  expect(reasonText("something_new")).toBe("something new");
  expect(issueIcon({ state: "open" })).toBe("🟢");
  expect(issueIcon({ state: "open", pull_request: { html_url: "" }, draft: true })).toBe("📝");
});
