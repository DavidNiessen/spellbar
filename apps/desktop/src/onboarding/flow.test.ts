import { describe, expect, it } from "vitest";
import { flow, INITIAL_FLOW, stepsFor, suggestedHotkeys } from "./flow";

const ids = (session: Parameters<typeof stepsFor>[0]) => stepsFor(session).map((step) => step.id);

describe("onboarding steps", () => {
  it("ask for permissions only where there is something to grant or know", () => {
    expect(ids("macos")).toEqual([
      "welcome",
      "hotkey",
      "permissions",
      "files",
      "clipboard",
      "ai",
      "done",
    ]);
    expect(ids("wayland")).toContain("permissions");
    expect(ids("windows")).not.toContain("permissions");
    expect(ids("x11")).not.toContain("permissions");
    expect(ids(null)).not.toContain("permissions");
  });

  it("move forward and back and stop at either end", () => {
    const steps = stepsFor("windows");
    expect(flow(steps, INITIAL_FLOW, { type: "back" })).toBe(INITIAL_FLOW);
    const second = flow(steps, INITIAL_FLOW, { type: "next" });
    expect(second).toEqual({ step: "hotkey", direction: "forward" });
    expect(flow(steps, second, { type: "back" })).toEqual({ step: "welcome", direction: "back" });
    const end = flow(steps, second, { type: "skipToEnd" });
    expect(end).toEqual({ step: "done", direction: "forward" });
    expect(flow(steps, end, { type: "next" })).toBe(end);
  });

  it("go to a step in the direction it lies", () => {
    const steps = stepsFor("macos");
    const files = flow(steps, INITIAL_FLOW, { type: "goTo", step: "files" });
    expect(files).toEqual({ step: "files", direction: "forward" });
    expect(flow(steps, files, { type: "goTo", step: "hotkey" })).toEqual({
      step: "hotkey",
      direction: "back",
    });
    // A step this session does not have changes nothing.
    expect(flow(stepsFor("x11"), files, { type: "goTo", step: "permissions" })).toBe(files);
  });

  it("suggest the default hotkey first on every platform", () => {
    for (const platform of ["macos", "windows", "linux"] as const) {
      expect(suggestedHotkeys(platform)[0]).toBe("Alt+Space");
      expect(new Set(suggestedHotkeys(platform)).size).toBe(3);
    }
    expect(suggestedHotkeys("macos").some((hotkey) => hotkey.includes("Cmd"))).toBe(true);
    expect(suggestedHotkeys("linux").some((hotkey) => hotkey.includes("Cmd"))).toBe(false);
  });
});
