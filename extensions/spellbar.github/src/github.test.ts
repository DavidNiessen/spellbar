import { cleanup, run } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import { fakeGitHub, issue, preferences, repository } from "./fixtures";
import { GitHubError, github, myIssues, query, repositories } from "./github";

afterEach(cleanup);

/** Runs `fn` inside a mock host with these routes; returns its result and the host. */
async function within<T>(routes: Parameters<typeof fakeGitHub>[0], fn: () => Promise<T>) {
  let result: T | undefined;
  let failure: unknown;
  const host = await run(
    async () => {
      try {
        result = await fn();
      } catch (error) {
        failure = error;
      }
    },
    { preferences, fetch: fakeGitHub(routes) },
  );
  return { result, failure, host };
}

test("encodes queries", () => {
  expect(query({ q: "is:pr author:@me", per_page: 30, all: false })).toBe(
    "?q=is%3Apr%20author%3A%40me&per_page=30&all=false",
  );
});

test("sends the token and GitHub's headers to api.github.com", async () => {
  const { result, host } = await within(
    { "GET /user/repos": { body: [repository(1, "octo/one")] } },
    () => repositories("owner", 2),
  );
  expect(result?.map((repo) => repo.full_name)).toEqual(["octo/one"]);
  const request = host.requests[0];
  expect(request?.url).toBe(
    "https://api.github.com/user/repos?sort=pushed&per_page=30&page=2&type=owner",
  );
  expect(request?.headers).toMatchObject({
    accept: "application/vnd.github+json",
    authorization: "Bearer secret",
    "x-github-api-version": "2022-11-28",
  });
});

test("leaves pull requests out of issue lists", async () => {
  const { result } = await within(
    {
      "GET /issues": {
        body: [
          issue(1, "octo/one"),
          issue(2, "octo/one", {
            pull_request: { html_url: "https://github.com/octo/one/pull/2" },
          }),
        ],
      },
    },
    () => myIssues("assigned"),
  );
  expect(result?.map((item) => item.number)).toEqual([1]);
});

test("explains refusals", async () => {
  const missing = await within({}, () => github("/user"));
  expect(missing.failure).toBeInstanceOf(GitHubError);
  expect((missing.failure as GitHubError).message).toBe("Not found, or the token cannot see it.");
  expect((missing.failure as GitHubError).status).toBe(404);

  const limited = await within(
    {
      "GET /user/repos": {
        status: 403,
        headers: { "x-ratelimit-remaining": "0", "x-ratelimit-reset": "0" },
        body: { message: "API rate limit exceeded" },
      },
    },
    () => repositories("all", 1),
  );
  expect((limited.failure as Error).message).toBe("GitHub's rate limit is used up.");

  const badToken = await run(
    async () => {
      await expect(repositories("all", 1)).rejects.toThrow("GitHub refused the token");
    },
    { preferences: { token: "wrong" }, fetch: fakeGitHub({}) },
  );
  expect(badToken.requests).toHaveLength(1);
});
