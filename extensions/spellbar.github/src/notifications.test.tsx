import { cleanup, render, renderWidget, run } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { fakeGitHub, notification, preferences } from "./fixtures";
import Notifications, { byRepository } from "./notifications";
import UnreadNotifications from "./unread-notifications";
import NotificationsWidget from "./widgets/notifications";

afterEach(cleanup);

const inbox = [
  notification("1", "octo/one"),
  notification("2", "octo/two", { reason: "review_requested" }),
  notification("3", "octo/one", { unread: false }),
];

test("groups notifications by repository", () => {
  expect(byRepository(inbox).map(([name, items]) => [name, items.length])).toEqual([
    ["octo/one", 2],
    ["octo/two", 1],
  ]);
});

test("opening a notification marks it read", async () => {
  const { view, host } = await render(Notifications, {
    preferences,
    fetch: fakeGitHub({
      "GET /notifications": { body: inbox.slice(0, 2) },
      "PATCH /notifications/threads/1": { status: 205 },
    }),
  });
  expect(view.findAll("list-section").map((section) => section.props.title)).toEqual([
    "octo/one",
    "octo/two",
  ]);
  await view.action("Open in Browser", { item: "1" });
  expect(host.opened).toEqual(["https://github.com/octo/one/issues/1"]);
  expect(host.requests.at(-1)).toMatchObject({ method: "PATCH" });
  expect(view.findAll("list-item").map((row) => row.props.id)).toEqual(["2"]);
});

test("marks everything read", async () => {
  const { view, host } = await render(Notifications, {
    preferences,
    fetch: fakeGitHub({
      "GET /notifications": { body: inbox.slice(0, 2) },
      "PUT /notifications": { status: 202, body: {} },
    }),
  });
  await view.action("Mark All as Read");
  expect(JSON.parse(host.requests.at(-1)?.body ?? "{}")).toEqual({ read: true });
  expect(host.toasts.at(-1)).toMatchObject({
    style: "success",
    title: "All notifications marked as read",
  });
  expect(view.find("empty-view")?.props.title).toBe("You're all caught up");
});

test("the background command shows the unread count in root search", async () => {
  const host = await run(UnreadNotifications, {
    preferences,
    fetch: fakeGitHub({ "GET /notifications": { body: inbox } }),
  });
  expect(host.subtitle).toBe("2 unread");
  expect(host.storage.get("unread-count")).toBe(2);
  const none = await run(UnreadNotifications, {
    preferences,
    fetch: fakeGitHub({ "GET /notifications": { body: [] } }),
  });
  expect(none.subtitle).toBe("No unread notifications");
});

test("the widget shows a count when small and the latest when bigger", async () => {
  const fetch = fakeGitHub({ "GET /notifications": { body: inbox } });
  const small = await renderWidget(NotificationsWidget, { size: "small", preferences, fetch });
  expect(small.view.find("widget-stat")?.props).toMatchObject({ value: "2", tone: "accent" });
  cleanup();
  const medium = await renderWidget(NotificationsWidget, { size: "medium", preferences, fetch });
  expect(medium.view.findAll("widget-list-item").map((row) => row.props.title)).toEqual([
    "Notification 1",
    "Notification 2",
  ]);
  await medium.view.action("Open in Browser", { item: "2" });
  expect(medium.host.opened).toEqual(["https://github.com/octo/two/issues/2"]);
});
