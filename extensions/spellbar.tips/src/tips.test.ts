import { cleanup, run } from "@spellbar/api/testing";
import { afterEach, expect, test, vi } from "vitest";
import ShowTip from "./show-tip";
import TipOfTheDay from "./tip-of-the-day";
import { nextTip, randomTip, shortcut, TIPS, type Tip, tipOfTheDay, tipText } from "./tips";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("tips are unique, short and end like sentences", () => {
  expect(new Set(TIPS.map((tip) => tip.id)).size).toBe(TIPS.length);
  for (const tip of TIPS) {
    expect(tipText(tip, "windows").length).toBeLessThanOrEqual(110);
    expect(tip.text).toMatch(/[.!]$/);
  }
});

test("shortcuts are written the platform's way", () => {
  expect(shortcut("mod+Shift+V", "macos")).toBe("⌘⇧V");
  expect(shortcut("mod+Shift+V", "linux")).toBe("Ctrl+Shift+V");
  expect(shortcut("Esc", "macos")).toBe("Esc");
  const tip = { id: "t", text: "[mod+K] opens actions; [Shift+Esc] goes home." };
  expect(tipText(tip, "macos")).toBe("⌘K opens actions; ⇧Esc goes home.");
  expect(tipText(tip, "windows")).toBe("Ctrl+K opens actions; Shift+Esc goes home.");
});

test("tips come in order and start over", () => {
  expect(nextTip(undefined)).toBe(TIPS[0]);
  expect(nextTip(TIPS[0]?.id)).toBe(TIPS[1]);
  expect(nextTip(TIPS.at(-1)?.id)).toBe(TIPS[0]);
  expect(nextTip("removed-tip")).toBe(TIPS[0]);
});

test("a random tip is never the last one", () => {
  for (const value of [0, 0.5, 0.999]) {
    expect(randomTip(TIPS[0]?.id, value).id).not.toBe(TIPS[0]?.id);
  }
});

test("the tip of the day stays the same all day and changes the next", () => {
  const morning = tipOfTheDay(new Date(2026, 11, 12, 7, 0));
  expect(tipOfTheDay(new Date(2026, 11, 12, 23, 59))).toBe(morning);
  expect(tipOfTheDay(new Date(2026, 11, 13, 0, 1))).not.toBe(morning);
});

test("Show Spellbar Tip shows the next tip each time", async () => {
  const host = await run(ShowTip);
  await run(ShowTip, { host });
  expect(host.huds).toEqual([
    `💡 ${tipText(TIPS[0] as Tip, "linux")}`,
    `💡 ${tipText(TIPS[1] as Tip, "linux")}`,
  ]);
  expect(host.storage.get("last-tip")).toBe(TIPS[1]?.id);
});

test("random order picks with Math.random", async () => {
  vi.spyOn(Math, "random").mockReturnValue(0);
  const host = await run(ShowTip, {
    preferences: { order: "random" },
    storage: { "last-tip": TIPS[0]?.id ?? "" },
  });
  expect(host.huds).toEqual([`💡 ${tipText(TIPS[1] as Tip, "linux")}`]);
});

test("Tip of the Day sets the subtitle, and shows the tip only when run by hand", async () => {
  vi.useFakeTimers({ now: new Date(2026, 11, 12, 9, 0), toFake: ["Date"] });
  const today = tipText(tipOfTheDay(new Date()), "linux");
  const background = await run(TipOfTheDay, { environment: { launchType: "background" } });
  expect(background.subtitle).toBe(today);
  expect(background.huds).toEqual([]);
  const byHand = await run(TipOfTheDay, { environment: { launchType: "userInitiated" } });
  expect(byHand.huds).toEqual([`💡 ${today}`]);
});
