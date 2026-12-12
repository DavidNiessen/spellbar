import { cleanup, render, renderWidget, run } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { hackerNewsApi, RSS } from "./fixtures";
import ReadFeeds, { dateText } from "./read-feeds";
import RefreshFeeds from "./refresh-feeds";
import Headlines from "./widgets/headlines";

afterEach(cleanup);

const preferences = { feeds: "https://blog.example/feed.xml hn:top", perFeed: "30" };
const fetch = (request: { url: string }) =>
  request.url.startsWith("https://blog.example/")
    ? { headers: { "content-type": "application/rss+xml" }, body: RSS }
    : hackerNewsApi(request as Parameters<typeof hackerNewsApi>[0]);

test("lists entries of every feed, newest first, and marks opened ones read", async () => {
  const { view, host } = await render(ReadFeeds, { preferences, fetch });
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual([
    "Newest post",
    "Older post",
    "Story two",
    "Story one",
  ]);
  expect(view.find("list-item")?.props.icon).toBe("🔵");
  await view.action("Open in Browser", { item: "p3" });
  expect(host.opened).toEqual(["https://blog.example/3"]);
  expect(view.findRow("p3").props.icon).toBe("⚪");
  expect(JSON.parse(String(host.storage.get("read")))).toEqual(["p3"]);
  expect(host.subtitle).toBe("3 unread in 2 feeds");
  await view.action("Open Comments", { item: "hn:1" });
  expect(host.opened.at(-1)).toBe("https://news.ycombinator.com/item?id=1");
});

test("filters by feed and hides read entries when asked", async () => {
  const { view } = await render(ReadFeeds, {
    preferences: { ...preferences, hideRead: true },
    storage: { read: JSON.stringify(["p1"]) },
    fetch,
  });
  expect(view.findAll("list-item")).toHaveLength(3);
  await view.selectDropdown("hn:top");
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual([
    "Story two",
    "Story one",
  ]);
  await view.action("Mark All as Read");
  expect(view.findAll("list-item")).toHaveLength(0);
  expect(view.find("empty-view")?.props.title).toBe("Nothing new");
});

test("says which addresses are not feeds", async () => {
  const { view } = await render(ReadFeeds, { preferences: { feeds: "nonsense" }, fetch });
  expect(view.find("empty-view")?.props.title).toBe("Not a feed address: nonsense");
});

test("reports feeds that fail", async () => {
  const { host } = await render(ReadFeeds, {
    preferences: { feeds: "https://gone.example/feed" },
    fetch: () => ({ status: 404, statusText: "Not Found", body: "" }),
  });
  expect(host.toasts.at(-1)).toMatchObject({
    style: "failure",
    title: "https://gone.example/feed did not load",
    message: "404 Not Found",
  });
});

test("the background refresh fills the cache the widget reads", async () => {
  const host = await run(RefreshFeeds, { preferences, fetch });
  expect(host.subtitle).toBe("4 unread in 2 feeds");
  const requests = host.requests.length;
  const { view } = await renderWidget(Headlines, { size: "medium", preferences, host });
  expect(view.findAll("widget-list-item").map((row) => row.props.title)).toEqual([
    "Newest post",
    "Older post",
    "Story two",
    "Story one",
  ]);
  expect(host.requests).toHaveLength(requests);
  cleanup();
  const small = await renderWidget(Headlines, { size: "small", preferences, host });
  expect(small.view.find("widget-stat")?.props.value).toBe("4");
});

test("formats dates briefly", () => {
  expect(dateText(0)).toBe("");
  expect(dateText(new Date(2026, 11, 5, 14, 3).getTime())).toBe("5 Dec, 14:03");
});
