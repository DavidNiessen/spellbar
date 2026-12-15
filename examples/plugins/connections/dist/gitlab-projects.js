// Built from src/ by @spellbar/cli; do not edit.

// src/gitlab-projects.tsx
import {
  Action,
  ActionPanel,
  fetch,
  getPreferenceValues,
  List,
  OAuthClient,
  showToast,
  Toast,
  usePromise
} from "@spellbar/api";
import { jsx, jsxs } from "react/jsx-runtime";
function gitlab() {
  const { gitlabClientId = "" } = getPreferenceValues();
  return new OAuthClient({
    provider: "gitlab.com",
    authorizeUrl: "https://gitlab.com/oauth/authorize",
    tokenUrl: "https://gitlab.com/oauth/token",
    clientId: gitlabClientId,
    scope: "read_api"
  });
}
async function loadProjects() {
  const token = await gitlab().accessToken();
  const response = await fetch(
    "https://gitlab.com/api/v4/projects?membership=true&order_by=last_activity_at&per_page=50",
    { headers: { Authorization: `Bearer ${token}` } }
  );
  if (!response.ok) throw new Error(`GitLab answered ${response.status}`);
  return await response.json();
}
function GitLabProjects() {
  const { gitlabClientId } = getPreferenceValues();
  const {
    data = [],
    isLoading,
    error,
    revalidate,
    mutate
  } = usePromise(loadProjects, [], {
    execute: Boolean(gitlabClientId)
  });
  async function signOut() {
    await gitlab().signOut();
    mutate([]);
    await showToast({ style: Toast.Style.Success, title: "Signed out of GitLab" });
  }
  if (!gitlabClientId) {
    return /* @__PURE__ */ jsx(List, { children: /* @__PURE__ */ jsx(
      List.EmptyView,
      {
        title: "No GitLab application",
        description: "Set the GitLab Application ID in Settings › Extensions › Connections."
      }
    ) });
  }
  return /* @__PURE__ */ jsxs(List, { isLoading, searchBarPlaceholder: "Filter projects", children: [
    error ? /* @__PURE__ */ jsx(
      List.EmptyView,
      {
        title: "Not signed in",
        description: error.message,
        actions: /* @__PURE__ */ jsx(ActionPanel, { children: /* @__PURE__ */ jsx(Action, { title: "Sign In", onAction: revalidate }) })
      }
    ) : null,
    data.map((project) => /* @__PURE__ */ jsx(
      List.Item,
      {
        id: String(project.id),
        title: project.name_with_namespace,
        ...project.description ? { subtitle: project.description } : {},
        accessories: [{ text: `★ ${project.star_count}` }],
        actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
          /* @__PURE__ */ jsx(Action.OpenUrl, { title: "Open in Browser", url: project.web_url }),
          /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Link", content: project.web_url }),
          /* @__PURE__ */ jsx(Action, { title: "Sign Out", style: "destructive", onAction: signOut })
        ] })
      },
      project.id
    ))
  ] });
}
export {
  GitLabProjects as default,
  gitlab
};
