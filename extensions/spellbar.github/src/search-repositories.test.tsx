import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { fakeGitHub, preferences, repository } from "./fixtures";
import SearchRepositories from "./search-repositories";

afterEach(cleanup);

test("searches as the user types, not before", async () => {
  const { view, host } = await render(SearchRepositories, {
    preferences,
    fetch: fakeGitHub({
      "GET /search/repositories": (request) => ({
        body: { items: request.url.includes("q=tauri") ? [repository(3, "tauri-apps/tauri")] : [] },
      }),
    }),
  });
  expect(host.requests).toHaveLength(0);
  expect(view.find("empty-view")?.props.title).toBe("Search GitHub repositories");
  await view.search("tauri");
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["tauri-apps/tauri"]);
  await view.search("nothing-like-this");
  expect(view.find("empty-view")?.props.title).toBe("No repositories found");
});

test("starts from the command's argument", async () => {
  const { view, host } = await render(SearchRepositories, {
    preferences,
    arguments: { query: "spellbar" },
    fetch: fakeGitHub({
      "GET /search/repositories": { body: { items: [repository(1, "octo/spellbar")] } },
    }),
  });
  expect(host.requests[0]?.url).toContain("q=spellbar");
  expect(view.findAll("list-item")).toHaveLength(1);
});
