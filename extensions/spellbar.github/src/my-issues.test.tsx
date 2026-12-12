import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { fakeGitHub, issue, preferences } from "./fixtures";
import MyIssues from "./my-issues";
import MyPullRequests from "./my-pull-requests";

afterEach(cleanup);

test("lists open issues across repositories with their details", async () => {
  const { view, host } = await render(MyIssues, {
    preferences,
    fetch: fakeGitHub({
      "GET /issues": (request) => ({
        body: request.url.includes("filter=created")
          ? [issue(8, "octo/two", { title: "Mine", comments: 0 })]
          : [issue(1, "octo/one", { labels: [{ name: "bug" }, { name: "ui" }] })],
      }),
    }),
  });
  const row = view.find("list-item");
  expect(row?.props).toMatchObject({ title: "Issue 1", subtitle: "octo/one#1", icon: "🟢" });
  expect(view.findAll("metadata-tag").map((tag) => tag.props.text)).toEqual(["bug", "ui"]);
  await view.action("Open in Browser");
  expect(host.opened).toEqual(["https://github.com/octo/one/issues/1"]);
  await view.selectDropdown("created");
  expect(view.findAll("list-item").map((item) => item.props.title)).toEqual(["Mine"]);
});

test("pull requests come from the search the dropdown picks", async () => {
  const { view, host } = await render(MyPullRequests, {
    preferences,
    fetch: fakeGitHub({
      "GET /search/issues": {
        body: {
          items: [issue(4, "octo/one", { pull_request: { html_url: "" }, title: "Add widget" })],
        },
      },
    }),
  });
  expect(decodeURIComponent(host.requests[0]?.url ?? "")).toContain(
    "is:pr is:open archived:false author:@me",
  );
  expect(view.find("list-item")?.props).toMatchObject({ title: "Add widget", icon: "🔀" });
  await view.selectDropdown("review");
  expect(decodeURIComponent(host.requests.at(-1)?.url ?? "")).toContain("review-requested:@me");
});
