import { cleanup, run } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { type Entry, feedSources, refresh, sortEntries, summary } from "./feeds";
import { hackerNewsApi } from "./fixtures";

afterEach(cleanup);

test("reads feed addresses from the preference", () => {
  expect(feedSources(" hn:top, https://a.example/feed  HN:Top\nnot-a-url ftp://x ")).toEqual({
    sources: ["hn:top", "https://a.example/feed"],
    invalid: ["not-a-url", "ftp://x"],
  });
  expect(feedSources(undefined).sources).toEqual(["hn:top"]);
});

test("sorts newest first and keeps undated entries in order at the end", () => {
  const entry = (id: string, date: number) => ({ id, date }) as Entry;
  expect(
    sortEntries([entry("a", 0), entry("b", 2), entry("c", 0), entry("d", 5)]).map((e) => e.id),
  ).toEqual(["d", "b", "a", "c"]);
});

test("a failing feed keeps its last entries and its error", async () => {
  let snapshot: Awaited<ReturnType<typeof refresh>> | undefined;
  await run(
    async () => {
      const first = await refresh(null);
      expect(first.entries.map((entry) => entry.title)).toEqual(["Story two", "Story one"]);
      snapshot = await refresh(first);
    },
    {
      preferences: { feeds: "hn:top https://down.example/feed.xml", perFeed: "10" },
      fetch: (request) =>
        request.url.startsWith("https://down.example")
          ? { status: 503, statusText: "Unavailable", body: "" }
          : hackerNewsApi(request),
    },
  );
  expect(snapshot?.feeds).toEqual([
    { source: "hn:top", title: "Hacker News" },
    {
      source: "https://down.example/feed.xml",
      title: "https://down.example/feed.xml",
      error: "503 Unavailable",
    },
  ]);
  expect(summary(snapshot ?? { refreshed: 0, feeds: [], entries: [] }, new Set(["hn:1"]))).toBe(
    "1 unread in 2 feeds · 1 failed",
  );
});
