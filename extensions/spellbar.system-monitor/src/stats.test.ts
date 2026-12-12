import { expect, test } from "vitest";
import { reading } from "./fixtures";
import { bytes, memoryShare, overviewMarkdown, summaryText, tone } from "./stats";

test("formats bytes", () => {
  expect(bytes(0)).toBe("0 B");
  expect(bytes(512)).toBe("512 B");
  expect(bytes(1536)).toBe("1.5 KB");
  expect(bytes(200 * 1024 ** 2)).toBe("200 MB");
  expect(bytes(16 * 1024 ** 3)).toBe("16.0 GB");
  expect(bytes(-5)).toBe("0 B");
});

test("shares and tones", () => {
  expect(memoryShare(reading)).toBe(50);
  expect(memoryShare({ ...reading, memory: null })).toBeNull();
  expect([tone(null), tone(10), tone(75), tone(95)]).toEqual([
    "neutral",
    "success",
    "warning",
    "danger",
  ]);
});

test("summaries say what is known", () => {
  expect(summaryText(reading)).toBe(
    "CPU 12% · Memory 8.0 GB of 16.0 GB (50%) · ↓ 1.5 MB/s ↑ 40.0 KB/s",
  );
  expect(summaryText({ ...reading, cpu: null, memory: null, network: null })).toBe(
    "The system load cannot be read here",
  );
  const markdown = overviewMarkdown(reading, [10, 20]);
  expect(markdown).toContain("| **Processor** | 12% | `██░░░░░░░░░░░░░░░░░░` |");
  expect(markdown).toContain("Average processor use over the last 2 readings: **15%**.");
});
