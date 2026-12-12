// The feeds the user follows: where they come from, fetching them, the cache the background
// refresh keeps for the list and the widget, and which entries were read.
import { fetch, getPreferenceValues, LocalStorage } from "@spellbar/api";
import { type FeedItem, parseFeed } from "./parse";

export interface Preferences {
  /** Feed addresses separated by spaces, commas or new lines. */
  feeds?: string;
  /** How many entries of each feed to keep. */
  perFeed?: string;
  hideRead?: boolean;
}

/** A Hacker News list, read from its official API. */
export const HACKER_NEWS = {
  "hn:top": { title: "Hacker News", list: "topstories" },
  "hn:best": { title: "Hacker News · Best", list: "beststories" },
  "hn:new": { title: "Hacker News · New", list: "newstories" },
  "hn:ask": { title: "Ask HN", list: "askstories" },
  "hn:show": { title: "Show HN", list: "showstories" },
} as const;

export type HackerNewsList = keyof typeof HACKER_NEWS;

/** A feed's entries as the list shows them: each knows its feed. */
export interface Entry extends FeedItem {
  feed: string;
  feedTitle: string;
}

/** The cached state of every feed. */
export interface Snapshot {
  /** When the feeds were last fetched, in milliseconds. */
  refreshed: number;
  feeds: { source: string; title: string; error?: string }[];
  entries: Entry[];
}

export const DEFAULT_FEEDS = "hn:top";
const SNAPSHOT_KEY = "snapshot";
const READ_KEY = "read";
/** Read marks kept; older ones are forgotten. */
const READ_LIMIT = 2000;

/** The feed addresses in the preferences, deduplicated; problems for the ones that are not. */
export function feedSources(text: string | undefined): { sources: string[]; invalid: string[] } {
  const sources: string[] = [];
  const invalid: string[] = [];
  for (const word of (text ?? DEFAULT_FEEDS).split(/[\s,]+/).filter(Boolean)) {
    const source = word.toLowerCase().startsWith("hn:") ? word.toLowerCase() : word;
    const valid = source in HACKER_NEWS || /^https?:\/\/[^\s/$.?#].[^\s]*$/i.test(source);
    if (!valid) invalid.push(word);
    else if (!sources.includes(source)) sources.push(source);
  }
  return { sources, invalid };
}

/** The preferences, with defaults. */
export function settings(): {
  sources: string[];
  invalid: string[];
  perFeed: number;
  hideRead: boolean;
} {
  const preferences = getPreferenceValues<Preferences>();
  const perFeed = Number(preferences.perFeed ?? 30);
  return {
    ...feedSources(preferences.feeds),
    perFeed: Number.isFinite(perFeed) && perFeed > 0 ? Math.min(perFeed, 100) : 30,
    hideRead: preferences.hideRead === true,
  };
}

interface HackerNewsItem {
  id: number;
  title?: string;
  url?: string;
  by?: string;
  time?: number;
  text?: string;
  score?: number;
  descendants?: number;
  dead?: boolean;
  deleted?: boolean;
}

async function json<T>(url: string): Promise<T> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`.trim());
  return (await response.json()) as T;
}

/** A Hacker News list through the official API: the IDs, then each story. */
async function hackerNews(
  source: HackerNewsList,
  count: number,
): Promise<{ title: string; items: FeedItem[] }> {
  const { title, list } = HACKER_NEWS[source];
  const ids = await json<number[]>(`https://hacker-news.firebaseio.com/v0/${list}.json`);
  const stories = await Promise.all(
    ids
      .slice(0, count)
      .map((id) =>
        json<HackerNewsItem | null>(`https://hacker-news.firebaseio.com/v0/item/${id}.json`),
      ),
  );
  const items = stories
    .filter((story): story is HackerNewsItem => story !== null && !story.dead && !story.deleted)
    .map((story) => {
      const comments = `https://news.ycombinator.com/item?id=${story.id}`;
      const points = story.score === undefined ? "" : `${story.score} points`;
      const replies = story.descendants === undefined ? "" : `${story.descendants} comments`;
      return {
        id: `hn:${story.id}`,
        title: story.title ?? "Untitled",
        link: story.url ?? comments,
        comments,
        ...(story.by ? { author: story.by } : {}),
        date: (story.time ?? 0) * 1000,
        summary: [points, replies].filter(Boolean).join(" · "),
      };
    });
  return { title, items };
}

/** One feed's title and entries. */
export async function loadFeed(
  source: string,
  count: number,
): Promise<{ title: string; items: FeedItem[] }> {
  if (source in HACKER_NEWS) return hackerNews(source as HackerNewsList, count);
  const response = await fetch(source, {
    headers: {
      Accept: "application/rss+xml, application/atom+xml, application/xml;q=0.9, */*;q=0.5",
    },
  });
  if (response.status >= 300 && response.status < 400) {
    const location = response.headers.get("location");
    throw new Error(
      location ? `The feed moved to ${location}: update the address` : "The feed moved",
    );
  }
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`.trim());
  const feed = parseFeed(await response.text());
  return { title: feed.title, items: feed.items.slice(0, count) };
}

/** Fetches every feed; a feed that fails keeps its error and its last entries. */
export async function refresh(previous: Snapshot | null = null): Promise<Snapshot> {
  const { sources, perFeed } = settings();
  const results = await Promise.all(
    sources.map(async (source) => {
      try {
        const feed = await loadFeed(source, perFeed);
        return {
          source,
          title: feed.title,
          entries: feed.items.map((item) => ({ ...item, feed: source, feedTitle: feed.title })),
        };
      } catch (error) {
        const kept = previous?.entries.filter((entry) => entry.feed === source) ?? [];
        const title = previous?.feeds.find((feed) => feed.source === source)?.title ?? source;
        return { source, title, error: (error as Error).message, entries: kept };
      }
    }),
  );
  return {
    refreshed: Date.now(),
    feeds: results.map(({ source, title, error }) => ({
      source,
      title,
      ...(error ? { error } : {}),
    })),
    entries: sortEntries(results.flatMap((result) => result.entries)),
  };
}

/** Newest first; entries without a date keep their feed's order at the end. */
export function sortEntries(entries: Entry[]): Entry[] {
  return entries
    .map((entry, index) => ({ entry, index }))
    .sort((a, b) => b.entry.date - a.entry.date || a.index - b.index)
    .map(({ entry }) => entry);
}

export async function loadSnapshot(): Promise<Snapshot | null> {
  const text = await LocalStorage.getItem<string>(SNAPSHOT_KEY);
  if (!text) return null;
  try {
    return JSON.parse(text) as Snapshot;
  } catch {
    return null;
  }
}

export async function saveSnapshot(snapshot: Snapshot): Promise<void> {
  await LocalStorage.setItem(SNAPSHOT_KEY, JSON.stringify(snapshot));
}

export async function readIds(): Promise<Set<string>> {
  const text = await LocalStorage.getItem<string>(READ_KEY);
  try {
    return new Set(text ? (JSON.parse(text) as string[]) : []);
  } catch {
    return new Set();
  }
}

export async function saveReadIds(ids: Set<string>): Promise<void> {
  await LocalStorage.setItem(READ_KEY, JSON.stringify([...ids].slice(-READ_LIMIT)));
}

/** How many entries of the snapshot are unread. */
export function unreadCount(snapshot: Snapshot, read: Set<string>): number {
  return snapshot.entries.filter((entry) => !read.has(entry.id)).length;
}

/** "3 unread in 2 feeds"; with failing feeds, how many failed. */
export function summary(snapshot: Snapshot, read: Set<string>): string {
  const unread = unreadCount(snapshot, read);
  const failed = snapshot.feeds.filter((feed) => feed.error).length;
  const feeds = `${snapshot.feeds.length} feed${snapshot.feeds.length === 1 ? "" : "s"}`;
  const text = unread === 0 ? `All read in ${feeds}` : `${unread} unread in ${feeds}`;
  return failed > 0 ? `${text} · ${failed} failed` : text;
}
