// The list of issues or pull requests that "My Issues", "My Pull Requests" and a repository's
// issues share: rows with a detail pane and the same actions.
import { Action, ActionPanel, List } from "@spellbar/api";
import type { ReactNode } from "react";
import { age, issueIcon, issueMarkdown, plural, repositoryName } from "./format";
import type { Issue } from "./github";

export interface IssueListProps {
  issues: Issue[];
  isLoading: boolean;
  error: Error | undefined;
  /** What the list holds, for the search field and the empty view. */
  noun: "issues" | "pull requests";
  navigationTitle?: string;
  searchBarAccessory?: ReactNode;
  /** Whether rows name their repository (lists across repositories do). */
  showRepository?: boolean;
  onReload: () => void;
}

function IssueDetail({ issue }: { issue: Issue }) {
  return (
    <List.Item.Detail
      markdown={issueMarkdown(issue)}
      metadata={
        <List.Item.Detail.Metadata>
          <List.Item.Detail.Metadata.Label title="Repository" text={repositoryName(issue)} />
          <List.Item.Detail.Metadata.Label title="Author" text={issue.user?.login ?? "ghost"} />
          <List.Item.Detail.Metadata.Label title="Comments" text={String(issue.comments)} />
          <List.Item.Detail.Metadata.Label
            title="Updated"
            text={new Date(issue.updated_at).toLocaleString()}
          />
          {issue.labels.length > 0 ? (
            <List.Item.Detail.Metadata.TagList title="Labels">
              {issue.labels.map((label) => (
                <List.Item.Detail.Metadata.TagList.Item key={label.name} text={label.name} />
              ))}
            </List.Item.Detail.Metadata.TagList>
          ) : null}
          <List.Item.Detail.Metadata.Separator />
          <List.Item.Detail.Metadata.Link
            title="On GitHub"
            text={`${repositoryName(issue)}#${issue.number}`}
            target={issue.html_url}
          />
        </List.Item.Detail.Metadata>
      }
    />
  );
}

export function IssueList({
  issues,
  isLoading,
  error,
  noun,
  navigationTitle,
  searchBarAccessory,
  showRepository = true,
  onReload,
}: IssueListProps) {
  const reload = (
    <Action title="Reload" icon={{ glyph: "refresh" }} shortcut="mod+r" onAction={onReload} />
  );
  return (
    <List
      isLoading={isLoading}
      isShowingDetail={issues.length > 0}
      searchBarPlaceholder={`Filter ${noun}`}
      searchBarAccessory={searchBarAccessory}
      {...(navigationTitle ? { navigationTitle } : {})}
    >
      {error && !isLoading ? (
        <List.EmptyView
          icon={{ glyph: "warning" }}
          title={`Could not load the ${noun}`}
          description={error.message}
          actions={<ActionPanel>{reload}</ActionPanel>}
        />
      ) : (
        <List.EmptyView
          icon={{ glyph: "list-checks" }}
          title={`No open ${noun}`}
          actions={<ActionPanel>{reload}</ActionPanel>}
        />
      )}
      {issues.map((issue) => {
        const repository = repositoryName(issue);
        return (
          <List.Item
            key={issue.id}
            id={String(issue.id)}
            title={issue.title}
            subtitle={showRepository ? `${repository}#${issue.number}` : `#${issue.number}`}
            icon={issueIcon(issue)}
            keywords={[
              repository,
              String(issue.number),
              ...issue.labels.map((label) => label.name),
            ]}
            accessories={[
              ...(issue.comments > 0
                ? [{ text: `💬 ${issue.comments}`, tooltip: plural(issue.comments, "comment") }]
                : []),
              { text: age(issue.updated_at), tooltip: `Updated ${issue.updated_at}` },
            ]}
            detail={<IssueDetail issue={issue} />}
            actions={
              <ActionPanel>
                <Action.OpenUrl url={issue.html_url} />
                <Action.Copy title="Copy Link" content={issue.html_url} shortcut="mod+shift+c" />
                <Action.Copy
                  title="Copy Reference"
                  content={`${repository}#${issue.number}`}
                  shortcut="mod+shift+r"
                />
                <ActionPanel.Section>{reload}</ActionPanel.Section>
              </ActionPanel>
            }
          />
        );
      })}
    </List>
  );
}
