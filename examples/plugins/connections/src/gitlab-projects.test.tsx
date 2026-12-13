import { cleanup, render, settle } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import GitLabProjects from "./gitlab-projects";

afterEach(cleanup);

const project = {
  id: 1,
  name_with_namespace: "Ada / Engine",
  description: "Analytical",
  web_url: "https://gitlab.com/ada/engine",
  star_count: 3,
};

test("signs in once and lists the projects with the token", async () => {
  const { view, host } = await render(GitLabProjects, {
    preferences: { gitlabClientId: "app-id" },
    oauthSignIn: () => ({
      accessToken: "secret-token",
      refreshToken: "refresh",
      expiresAt: null,
      scope: "read_api",
      tokenType: "Bearer",
      idToken: null,
    }),
    fetch: (request) => {
      expect(request.headers.authorization).toBe("Bearer secret-token");
      return { body: [project] };
    },
  });
  await settle(5);
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["Ada / Engine"]);
  expect(host.connections.tokens.get("gitlab.com")?.accessToken).toBe("secret-token");

  await view.action("Sign Out");
  expect(host.connections.tokens.has("gitlab.com")).toBe(false);
});

test("asks for the application ID first", async () => {
  const { view, host } = await render(GitLabProjects);
  expect(view.find("empty-view")?.props.title).toBe("No GitLab application");
  expect(host.calls.some((call) => call.method.startsWith("oauth."))).toBe(false);
});
