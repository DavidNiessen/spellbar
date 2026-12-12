// Built from src/ by @spellbar/cli; do not edit.

// src/widgets/headlines.tsx
import { Action, ActionPanel, open, usePromise, Widget } from "@spellbar/api";

// src/feeds.ts
import { fetch, getPreferenceValues, LocalStorage } from "@spellbar/api";

// src/parse.ts
var SUMMARY_LENGTH = 600;
var ENTITIES = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: " ",
  hellip: "…",
  mdash: "—",
  ndash: "–",
  rsquo: "’",
  lsquo: "‘",
  rdquo: "”",
  ldquo: "“",
  copy: "©"
};
function decodeEntities(text) {
  return text.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, name) => {
    if (name[0] === "#") {
      const code = name[1] === "x" || name[1] === "X" ? Number.parseInt(name.slice(2), 16) : Number(name.slice(1));
      return Number.isFinite(code) && code > 0 && code <= 1114111 ? String.fromCodePoint(code) : whole;
    }
    return ENTITIES[name.toLowerCase()] ?? whole;
  });
}
function textOf(inner2) {
  const unwrapped = inner2.replace(
    /<!\[CDATA\[([\s\S]*?)\]\]>/g,
    (_, data) => data.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
  );
  return decodeEntities(unwrapped.replace(/<[^>]*>/g, "")).trim();
}
function inner(xml, name) {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`<${escaped}(?:\\s[^>]*)?>([\\s\\S]*?)</${escaped}>`, "i").exec(xml);
  return match?.[1];
}
function field(xml, ...names) {
  for (const name of names) {
    const value = inner(xml, name);
    if (value !== void 0) return textOf(value);
  }
  return void 0;
}
function htmlToText(html, limit = SUMMARY_LENGTH) {
  const unwrapped = html.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1");
  const markup = /&lt;\/?[a-z]/i.test(unwrapped) ? decodeEntities(unwrapped) : unwrapped;
  const text = decodeEntities(
    markup.replace(/<(script|style)[\s\S]*?<\/\1>/gi, "").replace(/<br\s*\/?>|<\/(p|div|li|h\d)>/gi, "\n").replace(/<[^>]*>/g, "")
  ).replace(/[ \t\f\v ]+/g, " ").replace(/\s*\n\s*/g, "\n").replace(/\n{2,}/g, "\n").trim();
  return text.length > limit ? `${text.slice(0, limit - 1).trimEnd()}…` : text;
}
function atomLink(xml) {
  const links = [...xml.matchAll(/<link\b([^>]*)\/?>/gi)].map((match) => match[1] ?? "");
  const attribute = (attributes, name) => new RegExp(`\\b${name}\\s*=\\s*["']([^"']*)["']`, "i").exec(attributes)?.[1];
  const alternate = links.find((attributes) => (attribute(attributes, "rel") ?? "alternate") === "alternate") ?? links[0];
  return alternate ? decodeEntities(attribute(alternate, "href") ?? "") : "";
}
function parseDate(text) {
  if (!text) return 0;
  const time = Date.parse(text);
  return Number.isNaN(time) ? 0 : time;
}
function parseFeed(xml) {
  const isAtom = /<feed[\s>]/i.test(xml) && !/<rss[\s>]/i.test(xml);
  const blocks = (tag) => [...xml.matchAll(new RegExp(`<${tag}(?:\\s[^>]*)?>([\\s\\S]*?)</${tag}>`, "gi"))].map(
    (match) => match[1] ?? ""
  );
  if (isAtom) {
    const head = xml.split(/<entry[\s>]/i)[0] ?? "";
    return {
      title: field(head, "title") ?? "Untitled feed",
      link: atomLink(head),
      items: blocks("entry").map((entry) => {
        const link = atomLink(entry);
        return {
          id: field(entry, "id") || link,
          title: field(entry, "title") || "Untitled",
          link,
          ...optional("author", field(inner(entry, "author") ?? "", "name")),
          date: parseDate(field(entry, "updated", "published")),
          summary: htmlToText(inner(entry, "summary") ?? inner(entry, "content") ?? "")
        };
      })
    };
  }
  if (!/<(rss|rdf:RDF)[\s>]/i.test(xml) || !/<channel[\s>]/i.test(xml)) {
    throw new Error("This is not an RSS or Atom feed");
  }
  const channel = (inner(xml, "channel") ?? "").split(/<item[\s>]/i)[0] ?? "";
  return {
    title: field(channel, "title") ?? "Untitled feed",
    link: field(channel, "link") ?? "",
    items: blocks("item").map((item) => {
      const link = field(item, "link") ?? "";
      return {
        id: field(item, "guid") || link || field(item, "title") || "",
        title: field(item, "title") || "Untitled",
        link,
        ...optional("comments", field(item, "comments")),
        ...optional("author", field(item, "dc:creator", "author")),
        date: parseDate(field(item, "pubDate", "dc:date")),
        summary: htmlToText(inner(item, "content:encoded") ?? inner(item, "description") ?? "")
      };
    })
  };
}
function optional(key, value) {
  return value ? { [key]: value } : {};
}

// src/feeds.ts
var HACKER_NEWS = {
  "hn:top": { title: "Hacker News", list: "topstories" },
  "hn:best": { title: "Hacker News · Best", list: "beststories" },
  "hn:new": { title: "Hacker News · New", list: "newstories" },
  "hn:ask": { title: "Ask HN", list: "askstories" },
  "hn:show": { title: "Show HN", list: "showstories" }
};
var DEFAULT_FEEDS = "hn:top";
var SNAPSHOT_KEY = "snapshot";
var READ_KEY = "read";
function feedSources(text) {
  const sources = [];
  const invalid = [];
  for (const word of (text ?? DEFAULT_FEEDS).split(/[\s,]+/).filter(Boolean)) {
    const source = word.toLowerCase().startsWith("hn:") ? word.toLowerCase() : word;
    const valid = source in HACKER_NEWS || /^https?:\/\/[^\s/$.?#].[^\s]*$/i.test(source);
    if (!valid) invalid.push(word);
    else if (!sources.includes(source)) sources.push(source);
  }
  return { sources, invalid };
}
function settings() {
  const preferences = getPreferenceValues();
  const perFeed = Number(preferences.perFeed ?? 30);
  return {
    ...feedSources(preferences.feeds),
    perFeed: Number.isFinite(perFeed) && perFeed > 0 ? Math.min(perFeed, 100) : 30,
    hideRead: preferences.hideRead === true
  };
}
async function json(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`.trim());
  return await response.json();
}
async function hackerNews(source, count) {
  const { title, list } = HACKER_NEWS[source];
  const ids = await json(`https://hacker-news.firebaseio.com/v0/${list}.json`);
  const stories = await Promise.all(
    ids.slice(0, count).map(
      (id) => json(`https://hacker-news.firebaseio.com/v0/item/${id}.json`)
    )
  );
  const items = stories.filter((story) => story !== null && !story.dead && !story.deleted).map((story) => {
    const comments = `https://news.ycombinator.com/item?id=${story.id}`;
    const points = story.score === void 0 ? "" : `${story.score} points`;
    const replies = story.descendants === void 0 ? "" : `${story.descendants} comments`;
    return {
      id: `hn:${story.id}`,
      title: story.title ?? "Untitled",
      link: story.url ?? comments,
      comments,
      ...story.by ? { author: story.by } : {},
      date: (story.time ?? 0) * 1e3,
      summary: [points, replies].filter(Boolean).join(" · ")
    };
  });
  return { title, items };
}
async function loadFeed(source, count) {
  if (source in HACKER_NEWS) return hackerNews(source, count);
  const response = await fetch(source, {
    headers: {
      Accept: "application/rss+xml, application/atom+xml, application/xml;q=0.9, */*;q=0.5"
    }
  });
  if (response.status >= 300 && response.status < 400) {
    const location = response.headers.get("location");
    throw new Error(
      location ? `The feed moved to ${location}: update the address` : "The feed moved"
    );
  }
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`.trim());
  const feed = parseFeed(await response.text());
  return { title: feed.title, items: feed.items.slice(0, count) };
}
async function refresh(previous = null) {
  const { sources, perFeed } = settings();
  const results = await Promise.all(
    sources.map(async (source) => {
      try {
        const feed = await loadFeed(source, perFeed);
        return {
          source,
          title: feed.title,
          entries: feed.items.map((item) => ({ ...item, feed: source, feedTitle: feed.title }))
        };
      } catch (error) {
        const kept = previous?.entries.filter((entry) => entry.feed === source) ?? [];
        const title = previous?.feeds.find((feed) => feed.source === source)?.title ?? source;
        return { source, title, error: error.message, entries: kept };
      }
    })
  );
  return {
    refreshed: Date.now(),
    feeds: results.map(({ source, title, error }) => ({
      source,
      title,
      ...error ? { error } : {}
    })),
    entries: sortEntries(results.flatMap((result) => result.entries))
  };
}
function sortEntries(entries) {
  return entries.map((entry, index) => ({ entry, index })).sort((a, b) => b.entry.date - a.entry.date || a.index - b.index).map(({ entry }) => entry);
}
async function loadSnapshot() {
  const text = await LocalStorage.getItem(SNAPSHOT_KEY);
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}
async function saveSnapshot(snapshot) {
  await LocalStorage.setItem(SNAPSHOT_KEY, JSON.stringify(snapshot));
}
async function readIds() {
  const text = await LocalStorage.getItem(READ_KEY);
  try {
    return new Set(text ? JSON.parse(text) : []);
  } catch {
    return /* @__PURE__ */ new Set();
  }
}
function unreadCount(snapshot, read) {
  return snapshot.entries.filter((entry) => !read.has(entry.id)).length;
}

// src/widgets/headlines.tsx
import { jsx, jsxs } from "react/jsx-runtime";
var ROWS = { small: 0, medium: 4, large: 8 };
async function load() {
  const read = await readIds();
  let snapshot = await loadSnapshot();
  if (!snapshot) {
    snapshot = await refresh(null);
    await saveSnapshot(snapshot);
  }
  return { snapshot, read };
}
function Headlines({ size }) {
  const { data, error } = usePromise(load);
  if (error) {
    return /* @__PURE__ */ jsx(Widget, { title: "Headlines", children: /* @__PURE__ */ jsx(Widget.Empty, { message: error.message, icon: { glyph: "warning" } }) });
  }
  const unread = data ? data.snapshot.entries.filter((entry) => !data.read.has(entry.id)) : [];
  if (size === "small") {
    return /* @__PURE__ */ jsx(Widget, { title: "Headlines", children: /* @__PURE__ */ jsx(
      Widget.Stat,
      {
        value: data ? unreadCount(data.snapshot, data.read) : "…",
        label: "unread",
        icon: { glyph: "rich-text" },
        tone: unread.length > 0 ? "accent" : "neutral"
      }
    ) });
  }
  return /* @__PURE__ */ jsx(Widget, { title: "Headlines", children: /* @__PURE__ */ jsx(Widget.List, { empty: data ? "Nothing new" : "Loading…", children: unread.slice(0, ROWS[size]).map((entry) => /* @__PURE__ */ jsx(
    Widget.List.Item,
    {
      id: entry.id,
      title: entry.title,
      subtitle: entry.feedTitle,
      actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
        /* @__PURE__ */ jsx(
          Action,
          {
            title: "Open in Browser",
            onAction: () => open(entry.link || entry.comments || "")
          }
        ),
        entry.comments ? /* @__PURE__ */ jsx(Action, { title: "Open Comments", onAction: () => open(entry.comments ?? "") }) : null
      ] })
    },
    `${entry.feed} ${entry.id}`
  )) }) });
}
export {
  Headlines as default
};
