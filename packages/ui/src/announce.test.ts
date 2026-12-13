import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { announce, countMessage, createAnnouncer, createStreamAnnouncer } from "./announce";

const polite = () => document.querySelector('[data-spellbar-announcer="polite"]');
const assertive = () => document.querySelector('[data-spellbar-announcer="assertive"]');

describe("announce", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  it("speaks through one lasting live region per politeness", () => {
    announce("3 results");
    const region = polite();
    expect(region?.getAttribute("aria-live")).toBe("polite");
    expect(region?.textContent).toBe("");
    vi.advanceTimersByTime(60);
    expect(region?.textContent).toBe("3 results");

    announce("4 results");
    expect(polite()).toBe(region);
    vi.advanceTimersByTime(60);
    expect(region?.textContent).toBe("4 results");

    announce("Could not copy", "assertive");
    vi.advanceTimersByTime(60);
    expect(assertive()?.getAttribute("aria-live")).toBe("assertive");
    expect(assertive()?.textContent).toBe("Could not copy");
  });

  it("says the same text again by emptying the region first", () => {
    announce("Copied");
    vi.advanceTimersByTime(60);
    announce("Copied");
    expect(polite()?.textContent).toBe("");
    vi.advanceTimersByTime(60);
    expect(polite()?.textContent).toBe("Copied");
  });

  it("waits until messages settle and says only the last", () => {
    const announcer = createAnnouncer(400);
    announcer.say("1 result");
    vi.advanceTimersByTime(200);
    announcer.say("5 results");
    vi.advanceTimersByTime(399);
    expect(polite()).toBeNull();
    vi.advanceTimersByTime(60);
    expect(polite()?.textContent).toBe("5 results");

    announcer.say("dropped");
    announcer.cancel();
    vi.advanceTimersByTime(1000);
    expect(polite()?.textContent).toBe("5 results");

    announcer.say("now");
    announcer.flush();
    vi.advanceTimersByTime(60);
    expect(polite()?.textContent).toBe("now");
  });

  it("counts", () => {
    expect(countMessage(0, "result", "results")).toBe("No results");
    expect(countMessage(1, "result", "results")).toBe("1 result");
    expect(countMessage(12, "result", "results")).toBe("12 results");
  });

  it("reads streaming text by whole sentences, at most once per interval", () => {
    const stream = createStreamAnnouncer(1000);
    // Nothing whole yet; then the first sentence is said at once.
    stream.update("The meeting");
    vi.advanceTimersByTime(60);
    expect(polite()).toBeNull();
    stream.update("The meeting moves to Thursday. At ten");
    vi.advanceTimersByTime(60);
    expect(polite()?.textContent).toBe("The meeting moves to Thursday.");
    stream.update("The meeting moves to Thursday. At ten in room 4. Bring");
    vi.advanceTimersByTime(500);
    expect(polite()?.textContent).toBe("The meeting moves to Thursday.");
    vi.advanceTimersByTime(560);
    expect(polite()?.textContent).toBe("At ten in room 4.");
    stream.finish("The meeting moves to Thursday. At ten in room 4. Bring slides");
    vi.advanceTimersByTime(60);
    expect(polite()?.textContent).toBe("Bring slides");

    // A new answer that does not continue the old one starts over.
    stream.finish("Something else entirely");
    vi.advanceTimersByTime(60);
    expect(polite()?.textContent).toBe("Something else entirely");
    stream.reset();
    stream.update("Fresh. Start");
    vi.advanceTimersByTime(1100);
    expect(polite()?.textContent).toBe("Fresh.");
  });
});
