// The canvas widgets: their pages load only their own files, and their helpers compute what
// the charts show.
import { expect, test } from "vitest";
import "../assets/monitor/format.js";
import cpu from "../assets/monitor/cpu.html?raw";
import memory from "../assets/monitor/memory.html?raw";
import script from "../assets/monitor/monitor.js?raw";
import network from "../assets/monitor/network.html?raw";

const { bytes, push, rate, read, scale } = globalThis.spellbarMonitor;

test("the pages load the helpers, then the chart, from their own folder", () => {
  for (const [page, metric] of [
    [cpu, "cpu"],
    [memory, "memory"],
    [network, "network"],
  ] as const) {
    expect(page).toContain(`data-metric="${metric}"`);
    expect(page.indexOf('<script src="format.js">')).toBeLessThan(
      page.indexOf('<script src="monitor.js">'),
    );
    expect(page).not.toMatch(/(src|href)="(https?:)?\/\//);
    expect(page).not.toMatch(/<script>(?!<\/script>)/);
  }
});

test("the chart talks to the app only through the bridge", () => {
  expect(script).toContain("window.spellbar.system.stats()");
  expect(script).not.toMatch(/\bfetch\(|XMLHttpRequest|WebSocket/);
});

test("formats sizes and rates", () => {
  expect(bytes(1536)).toBe("1.5 KB");
  expect(rate(3 * 1024 ** 2)).toBe("3.0 MB/s");
});

test("reads each metric from a reading", () => {
  const stats = {
    cpu: { usage: 42.6 },
    memory: { used: 4 * 1024 ** 3, total: 16 * 1024 ** 3 },
    network: { receivedPerSecond: 2048, transmittedPerSecond: 512 },
  };
  expect(read("cpu", stats)).toEqual({ values: [42.6], text: "43%", detail: "Processor" });
  expect(read("memory", stats)).toEqual({ values: [25], text: "25%", detail: "4.0 GB of 16.0 GB" });
  expect(read("network", stats)).toEqual({
    values: [2048, 512],
    text: "↓ 2.0 KB/s",
    detail: "↑ 512 B/s",
  });
  expect(read("cpu", { ...stats, cpu: null })).toBeNull();
  expect(read("disk", stats)).toBeNull();
});

test("keeps a bounded history and scales it into the chart", () => {
  expect(push([1, 2, 3], 4, 3)).toEqual([2, 3, 4]);
  expect(scale([0, 50, 100], 100, 50, 100)).toEqual([
    { x: 0, y: 50 },
    { x: 50, y: 25 },
    { x: 100, y: 0 },
  ]);
  // Rates scale against the largest value, but never less than 1 KB/s.
  expect(scale([0, 512], 10, 10)).toEqual([
    { x: 0, y: 10 },
    { x: 10, y: 5 },
  ]);
  expect(scale([], 10, 10)).toEqual([]);
});
