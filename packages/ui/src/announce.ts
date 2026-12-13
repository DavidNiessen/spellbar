/**
 * Screen reader announcements (SET-9). One polite and one assertive live region per document,
 * created on first use and kept for the life of the window: live regions that are inserted
 * together with their text are not read by every screen reader, so messages always go into a
 * region that was already there.
 *
 * Use it for things that change without focus moving: result counts, a finished AI answer,
 * a saved setting. Messages that come quickly one after another (counts while typing,
 * streaming text) go through `createAnnouncer`, which waits until they settle.
 */

export type Politeness = "polite" | "assertive";

const ATTRIBUTE = "data-spellbar-announcer";

/** Hidden from sight, not from assistive technology. */
const HIDDEN_STYLE =
  "position:absolute;width:1px;height:1px;margin:-1px;padding:0;border:0;overflow:hidden;clip-path:inset(50%);white-space:nowrap;";

function region(politeness: Politeness, doc: Document): HTMLElement | null {
  if (!doc.body) return null;
  const existing = doc.querySelector<HTMLElement>(`[${ATTRIBUTE}="${politeness}"]`);
  if (existing) return existing;
  const element = doc.createElement("div");
  element.setAttribute(ATTRIBUTE, politeness);
  // No role: `aria-live` alone is read everywhere, and the page's own status and alert
  // elements stay the only ones with those roles.
  element.setAttribute("aria-live", politeness);
  element.setAttribute("aria-atomic", "true");
  element.setAttribute("style", HIDDEN_STYLE);
  doc.body.append(element);
  return element;
}

/** The pending writes per region, so a newer message replaces an older one. */
const pending = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

/**
 * Says `message` through the window's live region. The same text twice in a row is said
 * twice: the region is emptied first and filled a moment later.
 */
export function announce(
  message: string,
  politeness: Politeness = "polite",
  doc: Document = document,
): void {
  const element = region(politeness, doc);
  if (!element) return;
  clearTimeout(pending.get(element));
  element.textContent = "";
  pending.set(
    element,
    setTimeout(() => {
      element.textContent = message;
      pending.delete(element);
    }, 50),
  );
}

/** What `createAnnouncer` returns. */
export interface Announcer {
  /** Says `message` once nothing newer has come for the announcer's delay. */
  say(message: string): void;
  /** Says the waiting message now, if any. */
  flush(): void;
  /** Drops the waiting message. */
  cancel(): void;
}

/**
 * An announcer that waits until messages stop coming for `delayMs` and then says only the
 * last one, so typing or a streaming answer does not flood the screen reader.
 */
export function createAnnouncer(
  delayMs: number,
  politeness: Politeness = "polite",
  doc?: Document,
): Announcer {
  let waiting: string | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const flush = () => {
    clearTimeout(timer);
    if (waiting !== null) announce(waiting, politeness, doc);
    waiting = null;
  };
  return {
    say(message) {
      waiting = message;
      clearTimeout(timer);
      timer = setTimeout(flush, delayMs);
    },
    flush,
    cancel() {
      clearTimeout(timer);
      waiting = null;
    },
  };
}

/** "No results", "1 result", "12 results", with the noun given. */
export function countMessage(count: number, one: string, many: string): string {
  if (count === 0) return `No ${many}`;
  return count === 1 ? `1 ${one}` : `${count} ${many}`;
}

/** What `createStreamAnnouncer` returns. */
export interface StreamAnnouncer {
  /** The whole text so far; new whole sentences are said at most once per interval. */
  update(text: string): void;
  /** The finished text: says whatever was not said yet, at once. */
  finish(text: string): void;
  /** Forgets what was said, for the next stream; drops anything waiting. */
  reset(): void;
}

/**
 * Reads text that streams in (an AI answer, a translation) without reading every token: at
 * most once per `intervalMs` it says the sentences that are complete and not said yet, and
 * the rest when the stream finishes. Text that was replaced rather than extended (a
 * regenerated answer) starts over.
 */
export function createStreamAnnouncer(
  intervalMs = 1500,
  politeness: Politeness = "polite",
  doc?: Document,
): StreamAnnouncer {
  let said = 0;
  let latest = "";
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastSaid = 0;

  const speak = (upTo: number) => {
    const part = latest.slice(said, upTo).trim();
    said = upTo;
    lastSaid = Date.now();
    if (part) announce(part, politeness, doc);
  };
  /** The end of the last complete sentence (or line) after what was said. */
  const sentenceEnd = () => {
    const rest = latest.slice(said);
    let end = -1;
    for (const match of rest.matchAll(/[.!?…。！？](?=\s)|\n/g))
      end = match.index + match[0].length;
    return end < 0 ? -1 : said + end;
  };
  const tick = () => {
    timer = undefined;
    const end = sentenceEnd();
    if (end > said) speak(end);
  };

  return {
    update(text) {
      if (!text.startsWith(latest.slice(0, said))) said = 0;
      latest = text;
      if (timer !== undefined) return;
      const wait = Math.max(0, intervalMs - (Date.now() - lastSaid));
      timer = setTimeout(tick, wait);
    },
    finish(text) {
      clearTimeout(timer);
      timer = undefined;
      if (!text.startsWith(latest.slice(0, said))) said = 0;
      latest = text;
      speak(latest.length);
    },
    reset() {
      clearTimeout(timer);
      timer = undefined;
      said = 0;
      latest = "";
    },
  };
}
