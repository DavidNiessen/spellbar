import { expect, test } from "vitest";
import { decodeEntities, htmlToText, parseFeed } from "./parse";

const rss = `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/">
  <channel>
    <title>Example &amp; Co</title>
    <link>https://example.com/</link>
    <item>
      <title><![CDATA[Tauri 3 & friends]]></title>
      <link>https://example.com/tauri</link>
      <guid isPermaLink="false">post-1</guid>
      <comments>https://example.com/tauri#comments</comments>
      <dc:creator>Ada</dc:creator>
      <pubDate>Tue, 01 Dec 2026 10:00:00 GMT</pubDate>
      <description>&lt;p&gt;First &lt;b&gt;paragraph&lt;/b&gt;.&lt;/p&gt;&lt;p&gt;Second&amp;nbsp;one.&lt;/p&gt;</description>
    </item>
    <item>
      <title>No date</title>
      <link>https://example.com/undated</link>
    </item>
  </channel>
</rss>`;

const atom = `<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title type="text">An Atom Blog</title>
  <link href="https://blog.example.org/" rel="alternate"/>
  <link href="https://blog.example.org/feed.atom" rel="self"/>
  <entry>
    <title>Hello, Atom</title>
    <id>tag:blog.example.org,2026:1</id>
    <link rel="replies" href="https://blog.example.org/1#replies"/>
    <link rel="alternate" type="text/html" href="https://blog.example.org/1?a=1&amp;b=2"/>
    <updated>2026-12-02T08:30:00Z</updated>
    <author><name>Grace</name></author>
    <content type="html">&lt;p&gt;Body with &lt;a href="x"&gt;a link&lt;/a&gt;&lt;/p&gt;</content>
  </entry>
</feed>`;

test("reads RSS 2.0", () => {
  const feed = parseFeed(rss);
  expect(feed.title).toBe("Example & Co");
  expect(feed.items).toHaveLength(2);
  expect(feed.items[0]).toEqual({
    id: "post-1",
    title: "Tauri 3 & friends",
    link: "https://example.com/tauri",
    comments: "https://example.com/tauri#comments",
    author: "Ada",
    date: Date.parse("2026-12-01T10:00:00Z"),
    summary: "First paragraph.\nSecond one.",
  });
  expect(feed.items[1]).toMatchObject({ id: "https://example.com/undated", date: 0, summary: "" });
});

test("reads Atom", () => {
  const feed = parseFeed(atom);
  expect(feed.title).toBe("An Atom Blog");
  expect(feed.link).toBe("https://blog.example.org/");
  expect(feed.items[0]).toEqual({
    id: "tag:blog.example.org,2026:1",
    title: "Hello, Atom",
    link: "https://blog.example.org/1?a=1&b=2",
    author: "Grace",
    date: Date.parse("2026-12-02T08:30:00Z"),
    summary: "Body with a link",
  });
});

test("refuses what is not a feed", () => {
  expect(() => parseFeed("<html><body>Hi</body></html>")).toThrow("not an RSS or Atom feed");
});

test("decodes entities and shortens summaries", () => {
  expect(decodeEntities("&lt;a&gt; &#169; &#x1F600; &unknown;")).toBe("<a> © 😀 &unknown;");
  expect(htmlToText("<script>x()</script><p>a</p><p>b</p>")).toBe("a\nb");
  expect(htmlToText("word ".repeat(50), 20)).toBe("word word word word…");
});
