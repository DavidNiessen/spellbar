// Rows of repositories, shared by "My Repositories" and "Search Repositories".
import { Action, ActionPanel, List } from "@spellbar/api";
import { age } from "./format";
import type { Repository } from "./github";
import { RepositoryIssues } from "./repository-issues";

function RepositoryDetail({ repository }: { repository: Repository }) {
  const flags = [
    repository.private ? "Private" : "Public",
    repository.fork ? "Fork" : null,
    repository.archived ? "Archived" : null,
  ].filter((flag): flag is string => flag !== null);
  return (
    <List.Item.Detail
      markdown={`## ${repository.full_name}\n\n${repository.description ?? "_No description._"}`}
      metadata={
        <List.Item.Detail.Metadata>
          <List.Item.Detail.Metadata.Label
            title="Stars"
            text={`★ ${repository.stargazers_count}`}
          />
          <List.Item.Detail.Metadata.Label title="Forks" text={String(repository.forks_count)} />
          <List.Item.Detail.Metadata.Label
            title="Open Issues"
            text={String(repository.open_issues_count)}
          />
          <List.Item.Detail.Metadata.Label title="Language" text={repository.language ?? "—"} />
          <List.Item.Detail.Metadata.Label
            title="Default Branch"
            text={repository.default_branch}
          />
          <List.Item.Detail.Metadata.TagList title="Visibility">
            {flags.map((flag) => (
              <List.Item.Detail.Metadata.TagList.Item key={flag} text={flag} />
            ))}
          </List.Item.Detail.Metadata.TagList>
          <List.Item.Detail.Metadata.Separator />
          <List.Item.Detail.Metadata.Link
            title="On GitHub"
            text={repository.full_name}
            target={repository.html_url}
          />
        </List.Item.Detail.Metadata>
      }
    />
  );
}

export function RepositoryItem({ repository }: { repository: Repository }) {
  return (
    <List.Item
      id={String(repository.id)}
      title={repository.full_name}
      subtitle={repository.description ?? ""}
      icon={repository.private ? "🔒" : "📦"}
      keywords={[repository.name, repository.owner.login, repository.language ?? ""]}
      accessories={[
        { text: `★ ${repository.stargazers_count}`, tooltip: "Stars" },
        ...(repository.pushed_at
          ? [{ text: age(repository.pushed_at), tooltip: `Last push ${repository.pushed_at}` }]
          : []),
      ]}
      detail={<RepositoryDetail repository={repository} />}
      actions={
        <ActionPanel>
          <Action.OpenUrl url={repository.html_url} />
          <Action.Push
            title="Show Issues"
            icon={{ glyph: "list-checks" }}
            shortcut="mod+i"
            target={<RepositoryIssues repository={repository.full_name} pulls={false} />}
          />
          <Action.Push
            title="Show Pull Requests"
            icon={{ glyph: "git-branch" }}
            shortcut="mod+p"
            target={<RepositoryIssues repository={repository.full_name} pulls />}
          />
          <ActionPanel.Section title="Copy">
            <Action.Copy
              title="Copy Clone URL"
              content={repository.clone_url}
              shortcut="mod+shift+c"
            />
            <Action.Copy title="Copy SSH URL" content={repository.ssh_url} />
            <Action.Copy title="Copy Name" content={repository.full_name} />
          </ActionPanel.Section>
          <ActionPanel.Section>
            <Action.OpenUrl title="Open Issues in Browser" url={`${repository.html_url}/issues`} />
            <Action.OpenUrl
              title="Open Actions in Browser"
              url={`${repository.html_url}/actions`}
            />
          </ActionPanel.Section>
        </ActionPanel>
      }
    />
  );
}
