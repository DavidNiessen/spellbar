import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import SearchIssues from "./search-issues";
import type { Issue } from "./store";

afterEach(cleanup);

const titles = (rows: { props: Record<string, unknown> }[]) => rows.map((row) => row.props.title);

function stored(host: { storage: Map<string, unknown> }): Issue[] {
  return JSON.parse(String(host.storage.get("issues"))) as Issue[];
}

test("lists the sample issues, open ones first, with their details", async () => {
  const { view, host } = await render(SearchIssues, { preferences: { showClosed: true } });
  const sections = view.findAll("list-section");
  expect(sections.map((section) => section.props.title)).toEqual(["Open", "Closed"]);
  expect(titles(view.findAll("list-item"))).toEqual([
    "Search ignores accents",
    "Dark theme for the settings window",
    "Document the plugin API",
    "Crash when the clipboard holds an image",
  ]);
  // The first load keeps the sample in the plugin's storage.
  expect(stored(host)).toHaveLength(4);
});

test("hides closed issues when the preference says so, and filters by label", async () => {
  const { view } = await render(SearchIssues, { preferences: { showClosed: false } });
  expect(titles(view.findAll("list-item"))).not.toContain(
    "Crash when the clipboard holds an image",
  );
  await view.selectDropdown("docs");
  expect(titles(view.findAll("list-item"))).toEqual(["Document the plugin API"]);
});

test("closes and reopens an issue, and keeps the change", async () => {
  const { view, host } = await render(SearchIssues, { preferences: { showClosed: true } });
  await view.action("Close Issue", { item: "1" });
  expect(stored(host).find((issue) => issue.number === 1)?.state).toBe("closed");
  expect(host.toasts.at(-1)?.title).toBe("Closed #1");
  await view.action("Reopen Issue", { item: "1" });
  expect(stored(host).find((issue) => issue.number === 1)?.state).toBe("open");
});

test("deletes an issue only after asking", async () => {
  const kept = await render(SearchIssues, {
    preferences: { showClosed: true },
    confirm: false,
  });
  await kept.view.action("Delete Issue", { item: "2" });
  expect(stored(kept.host)).toHaveLength(4);
  cleanup();

  const { view, host } = await render(SearchIssues, {
    preferences: { showClosed: true },
    confirm: true,
  });
  await view.action("Delete Issue", { item: "2" });
  expect(stored(host).map((issue) => issue.number)).toEqual([1, 3, 4]);
});

test("imports issues from the sample server", async () => {
  const { view, host } = await render(SearchIssues, {
    preferences: { showClosed: true },
    fetch: (request) => {
      expect(request.url).toBe("https://jsonplaceholder.typicode.com/todos?_limit=3");
      return {
        body: [
          { id: 1, title: "first todo", completed: false },
          { id: 2, title: "second todo", completed: true },
        ],
      };
    },
  });
  await view.action("Import Sample Issues", { item: "1" });
  const imported = stored(host).filter((issue) => issue.labels.includes("imported"));
  expect(imported.map((issue) => [issue.number, issue.state])).toEqual([
    [5, "open"],
    [6, "closed"],
  ]);
  expect(host.toasts.at(-1)).toMatchObject({ style: "success", title: "Imported 2 issues" });
});

test("says why an import failed", async () => {
  const { view, host } = await render(SearchIssues, {
    preferences: { showClosed: true },
    deny: ["network"],
  });
  await view.action("Import Sample Issues", { item: "1" });
  expect(host.toasts.at(-1)?.style).toBe("failure");
  expect(stored(host)).toHaveLength(4);
});

test("opens an issue in a view of its own", async () => {
  const { view, host } = await render(SearchIssues, { preferences: { showClosed: true } });
  await view.action("Open Issue", { item: "4" });
  expect(host.top?.tree).toMatchObject({
    type: "detail",
    props: { navigationTitle: "Issue #4" },
  });
  await host.top?.action("Copy Title");
  expect(host.clipboard).toBe("Document the plugin API");
});
