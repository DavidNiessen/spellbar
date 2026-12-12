import { cleanup, run } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import sayHello from "./say-hello";

afterEach(cleanup);

test("copies a greeting with the preference and the argument", async () => {
  const host = await run(sayHello, { preferences: { greeting: "Hi" }, arguments: { name: "Ada" } });
  expect(host.clipboard).toBe("Hi, Ada!");
  expect(host.huds).toEqual(["Copied “Hi, Ada!”"]);
});

test("is refused without the clipboard capability", async () => {
  await expect(
    run(sayHello, { preferences: { greeting: "Hi" }, deny: ["clipboard.copy"] }),
  ).rejects.toMatchObject({ code: "PermissionDenied" });
});
