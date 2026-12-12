import { cleanup, render, renderWidget } from "@spellbar/api/testing";
import { afterEach, expect, test, vi } from "vitest";
import { reading } from "./fixtures";
import SystemOverview, { REFRESH_SECONDS } from "./system-overview";
import Load from "./widgets/load";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("shows the load and reads it again every few seconds", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  let usage = 10;
  const { view, host } = await render(SystemOverview, {
    systemStats: () => {
      usage += 10;
      return { ...reading, cpu: { usage } };
    },
  });
  expect(view.tree.props.markdown).toContain("| **Processor** | 20% |");
  expect(view.find("metadata-label", { title: "Memory" })?.props.text).toBe("50% used");
  vi.advanceTimersByTime(REFRESH_SECONDS * 1000);
  await view.settle();
  expect(view.tree.props.markdown).toContain("| **Processor** | 30% |");
  expect(view.tree.props.markdown).toContain("over the last 2 readings: **25%**");
  await view.action("Copy Summary");
  expect(host.clipboard).toMatch(/^CPU 30% · Memory 8.0 GB of 16.0 GB/);
  expect(host.calls.filter((call) => call.method === "system.stats")).toHaveLength(2);
});

test("explains a refusal", async () => {
  const { view } = await render(SystemOverview, { systemStats: reading, deny: ["system.stats"] });
  expect(view.tree.props.markdown).toContain("The system load cannot be read");
  expect(view.tree.props.markdown).toContain("Settings › Extensions");
});

test("the load widget shows a gauge when small and tiles when bigger", async () => {
  const small = await renderWidget(Load, { size: "small", systemStats: reading });
  expect(small.view.find("widget-gauge")?.props).toMatchObject({
    value: 12,
    text: "12%",
    tone: "success",
  });
  cleanup();
  const medium = await renderWidget(Load, { size: "medium", systemStats: reading });
  expect(
    medium.view.findAll("widget-tile").map((tile) => [tile.props.label, tile.props.value]),
  ).toEqual([
    ["Processor", "12%"],
    ["of 16.0 GB", "50%"],
    ["Download", "1.5 MB/s"],
  ]);
  cleanup();
  const denied = await renderWidget(Load, {
    size: "small",
    systemStats: reading,
    deny: ["system.stats"],
  });
  expect(denied.view.find("widget-empty")?.props.message).toContain("System Overview");
});
