import { cleanup, MockHost, renderWidget } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import Focus, { lastWeek } from "./focus";

afterEach(cleanup);

test("logs sessions against the goal", async () => {
  const host = new MockHost({ preferences: { goal: "60" } });
  const { view } = await renderWidget(Focus, { size: "small", host });
  expect(view.find("widget-gauge")?.props).toMatchObject({ value: 0, max: 60, tone: "accent" });
  await view.action("Log 25 Minutes");
  await view.action("Log 25 Minutes");
  await view.action("Log 25 Minutes");
  expect(view.find("widget-gauge")?.props).toMatchObject({ value: 75, tone: "success" });
  await view.action("Start Today Over");
  expect(view.find("widget-gauge")?.props.value).toBe(0);
});

test("shows the week when larger, and remembers it", async () => {
  const host = new MockHost({ preferences: { goal: "120" } });
  const small = await renderWidget(Focus, { size: "small", host });
  await small.view.action("Log 25 Minutes");
  const { view } = await renderWidget(Focus, { size: "large", host });
  const points = view.find("widget-chart")?.props.points as number[];
  expect(points).toHaveLength(7);
  expect(points.at(-1)).toBe(25);
  expect(view.findAll("widget-tile").map((tile) => tile.props.label)).toEqual([
    "Today",
    "This week",
    "Goals met",
  ]);
});

test("fills days without focus with zero", () => {
  expect(lastWeek({})).toEqual([0, 0, 0, 0, 0, 0, 0]);
});
