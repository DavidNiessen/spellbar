// "GitLab Projects": signs in with OAuth (the app opens GitLab in the browser the first time
// and keeps the tokens in the keychain), then lists the projects you are a member of.
import {
  Action,
  ActionPanel,
  fetch,
  getPreferenceValues,
  List,
  OAuthClient,
  showToast,
  Toast,
  usePromise,
} from "@spellbar/api";

interface Project {
  id: number;
  name_with_namespace: string;
  description: string | null;
  web_url: string;
  star_count: number;
}

export function gitlab(): OAuthClient {
  const { gitlabClientId = "" } = getPreferenceValues<{ gitlabClientId?: string }>();
  return new OAuthClient({
    provider: "gitlab.com",
    authorizeUrl: "https://gitlab.com/oauth/authorize",
    tokenUrl: "https://gitlab.com/oauth/token",
    clientId: gitlabClientId,
    scope: "read_api",
  });
}

async function loadProjects(): Promise<Project[]> {
  const token = await gitlab().accessToken();
  const response = await fetch(
    "https://gitlab.com/api/v4/projects?membership=true&order_by=last_activity_at&per_page=50",
    { headers: { Authorization: `Bearer ${token}` } },
  );
  if (!response.ok) throw new Error(`GitLab answered ${response.status}`);
  return (await response.json()) as Project[];
}

export default function GitLabProjects() {
  const { gitlabClientId } = getPreferenceValues<{ gitlabClientId?: string }>();
  const {
    data = [],
    isLoading,
    error,
    revalidate,
    mutate,
  } = usePromise(loadProjects, [], {
    execute: Boolean(gitlabClientId),
  });

  async function signOut() {
    await gitlab().signOut();
    mutate([]);
    await showToast({ style: Toast.Style.Success, title: "Signed out of GitLab" });
  }

  if (!gitlabClientId) {
    return (
      <List>
        <List.EmptyView
          title="No GitLab application"
          description="Set the GitLab Application ID in Settings › Extensions › Connections."
        />
      </List>
    );
  }
  return (
    <List isLoading={isLoading} searchBarPlaceholder="Filter projects">
      {error ? (
        <List.EmptyView
          title="Not signed in"
          description={error.message}
          actions={
            <ActionPanel>
              <Action title="Sign In" onAction={revalidate} />
            </ActionPanel>
          }
        />
      ) : null}
      {data.map((project) => (
        <List.Item
          key={project.id}
          id={String(project.id)}
          title={project.name_with_namespace}
          {...(project.description ? { subtitle: project.description } : {})}
          accessories={[{ text: `★ ${project.star_count}` }]}
          actions={
            <ActionPanel>
              <Action.OpenUrl title="Open in Browser" url={project.web_url} />
              <Action.Copy title="Copy Link" content={project.web_url} />
              <Action title="Sign Out" style="destructive" onAction={signOut} />
            </ActionPanel>
          }
        />
      ))}
    </List>
  );
}
