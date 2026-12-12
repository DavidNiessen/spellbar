import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { TimerEntry, WidgetContent } from "../ipc/types";
import { formatDuration, timerText, WidgetCard } from "./WidgetCard";

afterEach(cleanup);

function draw(content: WidgetContent | null) {
  return render(
    <WidgetCard id="w" title="Widget" size="medium" content={content} iconUrl={() => null} />,
  );
}

describe("widget templates", () => {
  it("draws stats, tiles, gauges and charts", () => {
    draw({
      title: "Build",
      body: {
        type: "stat",
        value: "42",
        unit: "ms",
        label: "Median",
        trend: { direction: "down", text: "3 ms", tone: "success" },
        icon: { type: "none" },
        tone: "neutral",
      },
      actions: [],
    });
    expect(screen.getByRole("region", { name: "Build" }).textContent).toContain("42ms");
    expect(screen.getByText(/3 ms/)).toBeTruthy();
    cleanup();

    draw({
      title: null,
      body: {
        type: "gauge",
        value: 30,
        min: 0,
        max: 60,
        label: "Disk",
        text: null,
        style: "ring",
        tone: "warning",
      },
      actions: [],
    });
    expect(screen.getByRole("img", { name: "Disk: 50%" })).toBeTruthy();
    cleanup();

    draw({
      title: null,
      body: {
        type: "chart",
        kind: "bar",
        points: [1, 2, 3],
        labels: [],
        value: null,
        label: "Load",
        tone: "accent",
      },
      actions: [],
    });
    expect(
      screen.getByRole("img", { name: "Load: 1, 2, 3" }).querySelectorAll("rect"),
    ).toHaveLength(3);
  });

  it("says what a list without rows means, and a widget still loading has its name", () => {
    draw({ title: "Inbox", body: { type: "list", items: [], empty: "Inbox zero" }, actions: [] });
    expect(screen.getByText("Inbox zero")).toBeTruthy();
    cleanup();
    draw(null);
    expect(screen.getByRole("region", { name: "Widget" })).toBeTruthy();
  });
});

describe("timers", () => {
  const timer = (fields: Partial<TimerEntry>): TimerEntry => ({
    id: "1",
    label: "Tea",
    endsAtMs: null,
    startedAtMs: null,
    pausedMs: null,
    totalMs: null,
    actions: [],
    ...fields,
  });

  it("count down, count up and stand still while paused", () => {
    expect(formatDuration(3_723_000)).toBe("1:02:03");
    expect(timerText(timer({ endsAtMs: 65_000 }), 0)).toBe("1:05");
    expect(timerText(timer({ startedAtMs: 0 }), 9_000)).toBe("0:09");
    expect(timerText(timer({ endsAtMs: 1, pausedMs: 30_000 }), 99_999)).toBe("0:30");
    expect(timerText(timer({ endsAtMs: 0 }), 5_000)).toBe("0:00");
  });
});
