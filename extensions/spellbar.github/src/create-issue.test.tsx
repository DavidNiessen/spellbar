import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import CreateIssue, { validate } from "./create-issue";
import { fakeGitHub, issue, preferences, repository } from "./fixtures";

afterEach(cleanup);

test("validates the fields", () => {
  expect(validate({ repository: "", title: " " })).toEqual({
    repository: "Choose a repository",
    title: "An issue needs a title",
  });
  expect(validate({ repository: "octo/one", title: "x".repeat(300) })).toEqual({
    title: "Titles stay under 256 characters",
  });
  expect(validate({ repository: "octo/one", title: "Fine" })).toBeNull();
});

test("offers the user's repositories that are not archived", async () => {
  const { view } = await render(CreateIssue, {
    preferences,
    fetch: fakeGitHub({
      "GET /user/repos": {
        body: [repository(1, "octo/one"), repository(2, "octo/old", { archived: true })],
      },
    }),
  });
  expect(view.findAll("dropdown-item").map((item) => item.props.value)).toEqual(["octo/one"]);
});

test("creates the issue and opens it", async () => {
  const { view, host } = await render(CreateIssue, {
    preferences,
    fetch: fakeGitHub({
      "GET /user/repos": { body: [repository(1, "octo/one")] },
      "POST /repos/octo/one/issues": (request) => ({
        status: 201,
        body: issue(42, "octo/one", { title: JSON.parse(request.body ?? "{}").title }),
      }),
    }),
  });
  await view.submit({ repository: "octo/one", title: " Crash ", body: "", openAfter: true });
  expect(JSON.parse(host.requests.at(-1)?.body ?? "{}")).toEqual({ title: "Crash" });
  expect(host.opened).toEqual(["https://github.com/octo/one/issues/42"]);
  expect(host.huds).toEqual(["Created octo/one#42"]);
  expect(host.closed).toBe(true);
});

test("keeps the form open with GitHub's reason when it fails", async () => {
  const { view, host } = await render(CreateIssue, {
    preferences,
    fetch: fakeGitHub({
      "GET /user/repos": { body: [repository(1, "octo/one")] },
      "POST /repos/octo/one/issues": {
        status: 410,
        body: { message: "Issues are disabled for this repo" },
      },
    }),
  });
  await view.submit({ repository: "octo/one", title: "Crash" });
  expect(view.rejection).toEqual({ errors: {}, message: "Issues are disabled for this repo" });
  expect(host.closed).toBe(false);
  await view.submit({ repository: "", title: "" });
  expect(view.rejection?.errors).toEqual({
    repository: "Choose a repository",
    title: "An issue needs a title",
  });
});
