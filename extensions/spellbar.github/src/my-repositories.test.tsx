import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { fakeGitHub, issue, preferences, repository } from "./fixtures";
import { PAGE_SIZE } from "./github";
import MyRepositories from "./my-repositories";

afterEach(cleanup);

const page = (start: number, count: number) =>
  Array.from({ length: count }, (_, index) =>
    repository(start + index, `octo/repo-${start + index}`),
  );

test("lists repositories with details and loads more pages", async () => {
  const pages: Record<string, ReturnType<typeof page>> = {
    "1": page(1, PAGE_SIZE),
    "2": page(PAGE_SIZE + 1, 2),
  };
  const { view, host } = await render(MyRepositories, {
    preferences,
    fetch: fakeGitHub({
      "GET /user/repos": (request) => ({
        body: pages[/[?&]page=(\d+)/.exec(request.url)?.[1] ?? ""] ?? [],
      }),
    }),
  });
  expect(view.findAll("list-item")).toHaveLength(PAGE_SIZE);
  expect(view.tree.props.hasMore).toBe(true);
  expect(view.find("list-item")?.props).toMatchObject({
    title: "octo/repo-1",
    subtitle: "About repo-1",
  });
  await view.invoke(view.tree, "onLoadMore");
  expect(view.findAll("list-item")).toHaveLength(PAGE_SIZE + 2);
  expect(view.tree.props.hasMore).toBe(false);
  expect(host.requests.map((request) => /[?&]page=(\d+)/.exec(request.url)?.[1])).toContain("2");
});

test("filters by type and copies clone URLs", async () => {
  const { view, host } = await render(MyRepositories, {
    preferences,
    fetch: fakeGitHub({
      "GET /user/repos": (request) => ({
        body: request.url.includes("type=private")
          ? [repository(9, "octo/secret", { private: true })]
          : [repository(1, "octo/one")],
      }),
    }),
  });
  await view.selectDropdown("private");
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["octo/secret"]);
  expect(view.find("list-item")?.props.icon).toBe("🔒");
  await view.action("Copy Clone URL");
  expect(host.clipboard).toBe("https://github.com/octo/secret.git");
});

test("pushes a repository's issues and pull requests", async () => {
  const { view, host } = await render(MyRepositories, {
    preferences,
    fetch: fakeGitHub({
      "GET /user/repos": { body: [repository(1, "octo/one")] },
      "GET /repos/octo/one/issues": { body: [issue(5, "octo/one", { title: "Crash on start" })] },
      "GET /search/issues": {
        body: {
          items: [issue(6, "octo/one", { title: "Fix crash", pull_request: { html_url: "" } })],
        },
      },
    }),
  });
  await view.action("Show Issues");
  const issues = host.top;
  expect(issues?.findAll("list-item").map((row) => row.props.title)).toEqual(["Crash on start"]);
  expect(issues?.tree.props.navigationTitle).toBe("octo/one · Issues");
  await issues?.action("Copy Reference");
  expect(host.clipboard).toBe("octo/one#5");
  issues?.close();
  await view.action("Show Pull Requests");
  expect(host.top?.findAll("list-item").map((row) => row.props.title)).toEqual(["Fix crash"]);
  expect(host.requests.at(-1)?.url).toContain(encodeURIComponent("repo:octo/one is:pr is:open"));
});

test("says why nothing loaded", async () => {
  const { view } = await render(MyRepositories, {
    preferences: { token: "expired" },
    fetch: fakeGitHub({}),
  });
  expect(view.find("empty-view")?.props).toMatchObject({
    title: "Could not load your repositories",
    description: "GitHub refused the token. Set a valid one in Settings › Extensions › GitHub.",
  });
});
