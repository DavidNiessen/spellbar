import { describe, expect, it } from "vitest";
import { defineTool } from "./tools";

describe("defineTool", () => {
  it("wraps run and answers null for nothing", async () => {
    const tool = defineTool<{ name: string }>({ run: ({ name }) => ({ hello: name }) });
    expect(tool.spellbarTool).toBe(true);
    await expect(tool({ name: "Ada" })).resolves.toEqual({ hello: "Ada" });
    const quiet = defineTool({ run: () => undefined });
    await expect(quiet({})).resolves.toBeNull();
  });

  it("passes errors on and refuses a definition without run", async () => {
    const failing = defineTool({
      run: () => {
        throw new Error("offline");
      },
    });
    await expect(failing({})).rejects.toThrow("offline");
    expect(() => defineTool({} as never)).toThrow("run");
  });
});
