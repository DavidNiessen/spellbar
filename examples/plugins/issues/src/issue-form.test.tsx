import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import CreateIssue from "./create-issue";
import type { Issue } from "./store";

afterEach(cleanup);

test("asks for a longer title", async () => {
  const { view, host } = await render(CreateIssue, { preferences: { author: "Grace" } });
  await view.submit({ title: "Bug" });
  expect(view.rejection?.errors.title).toBe("Give the issue a title of at least four characters");
  expect(host.storage.has("issues")).toBe(false);
});

test("creates an issue in the author's name", async () => {
  const { view, host } = await render(CreateIssue, { preferences: { author: "Grace" } });
  expect(view.tree.props.description).toBe("Opened by Grace. Kept in the plugin's own storage.");
  await view.submit({
    title: "Results flicker while typing",
    body: "Seen on a slow machine.",
    labels: ["bug", "search"],
    priority: "low",
    urgent: true,
    // As the app's date picker sends it.
    due: "2027-01-15",
  });
  const issues = JSON.parse(String(host.storage.get("issues"))) as Issue[];
  const created = issues.at(-1);
  expect(created).toMatchObject({
    number: 5,
    title: "Results flicker while typing",
    author: "Grace",
    labels: ["bug", "search", "urgent"],
    // Urgent issues are high priority whatever the dropdown says.
    priority: "high",
    state: "open",
    due: new Date(2027, 0, 15).toISOString(),
  });
  expect(host.toasts.at(-1)).toMatchObject({ style: "success", title: "Created issue #5" });
});
