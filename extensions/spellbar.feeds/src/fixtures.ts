// Test data: a small Hacker News API and an RSS feed for the mock host's `fetch`.
import type { MockRequest, MockResponse } from "@spellbar/api/testing";

const stories: Record<number, object> = {
  1: {
    id: 1,
    title: "Story one",
    url: "https://one.example/",
    by: "ada",
    time: 1_765_000_000,
    score: 120,
    descendants: 33,
  },
  2: {
    id: 2,
    title: "Story two",
    by: "grace",
    time: 1_765_100_000,
    score: 7,
    descendants: 0,
    text: "Ask HN",
  },
  3: { id: 3, dead: true },
};

export function hackerNewsApi(request: MockRequest): MockResponse {
  const base = "https://hacker-news.firebaseio.com/v0/";
  if (!request.url.startsWith(base)) return { status: 404, body: "" };
  const path = request.url.slice(base.length);
  if (path === "topstories.json") return { body: [1, 2, 3] as unknown as object };
  const id = /^item\/(\d+)\.json$/.exec(path)?.[1];
  return { body: (id && stories[Number(id)]) || {} };
}

export const RSS = `<rss version="2.0"><channel><title>Example Blog</title><link>https://blog.example/</link>
<item><title>Newest post</title><link>https://blog.example/3</link><guid>p3</guid><pubDate>Thu, 03 Dec 2026 09:00:00 GMT</pubDate><description>Three</description></item>
<item><title>Older post</title><link>https://blog.example/1</link><guid>p1</guid><pubDate>Tue, 01 Dec 2026 09:00:00 GMT</pubDate><description>One</description></item>
</channel></rss>`;
