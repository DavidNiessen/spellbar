import { cleanup, run } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import countOpen from "./count-open";
import type { Issue } from "./store";

afterEach(cleanup);

const issue = (number: number, state: Issue["state"]): Issue => ({
  number,
  title: `Issue ${number}`,
  body: "",
  author: "Ada",
  labels: [],
  state,
  priority: "normal",
  created: "2026-12-01T08:00:00Z",
});

test("shows how many issues are open", async () => {
  const host = await run(countOpen);
  // The sample has three open issues.
  expect(host.subtitle).toBe("3 open issues");
});

test("says one issue, not one issues", async () => {
  const host = await run(countOpen, {
    storage: { issues: JSON.stringify([issue(1, "open"), issue(2, "closed")]) },
  });
  expect(host.subtitle).toBe("1 open issue");
});
