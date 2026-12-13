import { describe, expect, it } from "vitest";
import {
  countTasks,
  countWords,
  isDoneTask,
  isTask,
  titleOf,
  toggleTask,
  toggleTaskList,
} from "./markdown";

describe("note markdown", () => {
  it("recognizes tasks in every list style", () => {
    expect(isTask("- [ ] milk")).toBe(true);
    expect(isTask("  * [x] eggs")).toBe(true);
    expect(isTask("3. [X] bread")).toBe(true);
    expect(isTask("- [ ]")).toBe(true);
    expect(isTask("- [] nope")).toBe(false);
    expect(isTask("[ ] nope")).toBe(false);
    expect(isDoneTask("- [x] done")).toBe(true);
    expect(isDoneTask("- [ ] open")).toBe(false);
  });

  it("ticks and unticks a task, keeping the rest of the line", () => {
    expect(toggleTask("- [ ] milk")).toBe("- [x] milk");
    expect(toggleTask("  1. [X] eggs")).toBe("  1. [ ] eggs");
    expect(toggleTask("plain line")).toBeNull();
  });

  it("turns lines into tasks and back", () => {
    expect(toggleTaskList("milk")).toBe("- [ ] milk");
    expect(toggleTaskList("  - milk")).toBe("  - [ ] milk");
    expect(toggleTaskList("2. milk")).toBe("2. [ ] milk");
    expect(toggleTaskList("- [x] milk")).toBe("- milk");
  });

  it("counts tasks outside code and words without marks", () => {
    const text = "# Plan\n\n- [x] one\n- [ ] two\n```\n- [ ] not a task\n```\n";
    expect(countTasks(text)).toEqual({ done: 1, total: 2 });
    expect(countWords("# Hello **big** world - ok")).toBe(4);
    expect(countWords("")).toBe(0);
  });

  it("takes the title from the first line with text", () => {
    expect(titleOf("\n\n# **Launch** plan\nbody")).toBe("Launch plan");
    expect(titleOf("---\n- [ ] Buy milk")).toBe("Buy milk");
    expect(titleOf("  \n")).toBeNull();
  });
});
