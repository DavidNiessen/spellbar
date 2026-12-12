// RSS 2.0, RSS 1.0 (RDF) and Atom, read without a DOM: the plugin runtime has none. The
// parser is tolerant: it reads the elements feeds use and ignores everything else.

/** One entry of a feed. */
export interface FeedItem {
  /** Stable across refreshes: the guid or id, else the link. */
  id: string;
  title: string;
  link: string;
  /** Discussion page, where the feed names one (Hacker News, many blogs). */
  comments?: string;
  author?: string;
  /** Milliseconds since the epoch; 0 when the feed gives no date. */
  date: number;
  /** Plain text, at most {@link SUMMARY_LENGTH} characters. */
  summary: string;
}

/** A parsed feed. */
export interface ParsedFeed {
  title: string;
  link: string;
  items: FeedItem[];
}

export const SUMMARY_LENGTH = 600;

const ENTITIES: Record<string, string> = {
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
  copy: "©",
};

/** Decodes character references: named, decimal and hexadecimal. */
export function decodeEntities(text: string): string {
  return text.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, name: string) => {
    if (name[0] === "#") {
      const code =
        name[1] === "x" || name[1] === "X"
          ? Number.parseInt(name.slice(2), 16)
          : Number(name.slice(1));
      return Number.isFinite(code) && code > 0 && code <= 0x10ffff
        ? String.fromCodePoint(code)
        : whole;
    }
    return ENTITIES[name.toLowerCase()] ?? whole;
  });
}

/** An element's text: CDATA unwrapped, entities decoded, trimmed. */
function textOf(inner: string): string {
  const unwrapped = inner.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, (_, data: string) =>
    data.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;"),
  );
  return decodeEntities(unwrapped.replace(/<[^>]*>/g, "")).trim();
}

/** The raw inner XML of the first `name` element (any namespace prefix kept as written). */
function inner(xml: string, name: string): string | undefined {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`<${escaped}(?:\\s[^>]*)?>([\\s\\S]*?)</${escaped}>`, "i").exec(xml);
  return match?.[1];
}

/** The first element's text, or undefined. */
function field(xml: string, ...names: string[]): string | undefined {
  for (const name of names) {
    const value = inner(xml, name);
    if (value !== undefined) return textOf(value);
  }
  return undefined;
}

/** HTML as plain text: tags out, block ends as line breaks, entities decoded, short. */
export function htmlToText(html: string, limit = SUMMARY_LENGTH): string {
  const unwrapped = html.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1");
  // Feeds escape their HTML once more inside the XML.
  const markup = /&lt;\/?[a-z]/i.test(unwrapped) ? decodeEntities(unwrapped) : unwrapped;
  const text = decodeEntities(
    markup
      .replace(/<(script|style)[\s\S]*?<\/\1>/gi, "")
      .replace(/<br\s*\/?>|<\/(p|div|li|h\d)>/gi, "\n")
      .replace(/<[^>]*>/g, ""),
  )
    .replace(/[ \t\f\v ]+/g, " ")
    .replace(/\s*\n\s*/g, "\n")
    .replace(/\n{2,}/g, "\n")
    .trim();
  return text.length > limit ? `${text.slice(0, limit - 1).trimEnd()}…` : text;
}

/** The `href` of an Atom entry's alternate (or only) link. */
function atomLink(xml: string): string {
  const links = [...xml.matchAll(/<link\b([^>]*)\/?>/gi)].map((match) => match[1] ?? "");
  const attribute = (attributes: string, name: string) =>
    new RegExp(`\\b${name}\\s*=\\s*["']([^"']*)["']`, "i").exec(attributes)?.[1];
  const alternate =
    links.find((attributes) => (attribute(attributes, "rel") ?? "alternate") === "alternate") ??
    links[0];
  return alternate ? decodeEntities(attribute(alternate, "href") ?? "") : "";
}

function parseDate(text: string | undefined): number {
  if (!text) return 0;
  const time = Date.parse(text);
  return Number.isNaN(time) ? 0 : time;
}

/** Parses an RSS or Atom document; throws when it is neither. */
export function parseFeed(xml: string): ParsedFeed {
  const isAtom = /<feed[\s>]/i.test(xml) && !/<rss[\s>]/i.test(xml);
  const blocks = (tag: string) =>
    [...xml.matchAll(new RegExp(`<${tag}(?:\\s[^>]*)?>([\\s\\S]*?)</${tag}>`, "gi"))].map(
      (match) => match[1] ?? "",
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
          summary: htmlToText(inner(entry, "summary") ?? inner(entry, "content") ?? ""),
        };
      }),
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
        summary: htmlToText(inner(item, "content:encoded") ?? inner(item, "description") ?? ""),
      };
    }),
  };
}

/** `{ [key]: value }` when there is a value, so optional fields stay absent. */
function optional<K extends string>(key: K, value: string | undefined): { [P in K]?: string } {
  return value ? ({ [key]: value } as { [P in K]: string }) : {};
}
