// "Search Issues": a list with a detail pane, a dropdown, pushed views and many actions.
import {
  Action,
  ActionPanel,
  confirmAlert,
  Detail,
  fetch,
  List,
  showToast,
  Toast,
  usePreferences,
  usePromise,
} from "@spellbar/api";
import { useState } from "react";
import { IssueForm } from "./issue-form";
import { type Issue, loadIssues, priorityIcon, saveIssues } from "./store";

function markdown(issue: Issue): string {
  return `# ${issue.title}\n\n${issue.body}`;
}

function Metadata({ issue }: { issue: Issue }) {
  return (
    <Detail.Metadata>
      <Detail.Metadata.Label title="State" text={issue.state === "open" ? "Open" : "Closed"} />
      <Detail.Metadata.Label title="Author" text={issue.author} />
      <Detail.Metadata.Label
        title="Priority"
        text={`${priorityIcon[issue.priority]} ${issue.priority}`}
      />
      <Detail.Metadata.TagList title="Labels">
        {issue.labels.map((label) => (
          <Detail.Metadata.TagList.Item key={label} text={label} />
        ))}
      </Detail.Metadata.TagList>
      <Detail.Metadata.Separator />
      <Detail.Metadata.Link
        title="Discussion"
        text={`#${issue.number}`}
        target={`https://example.com/issues/${issue.number}`}
      />
    </Detail.Metadata>
  );
}

function IssueDetail({ issue }: { issue: Issue }) {
  return (
    <Detail
      navigationTitle={`Issue #${issue.number}`}
      markdown={markdown(issue)}
      metadata={<Metadata issue={issue} />}
      actions={
        <ActionPanel>
          <Action.Copy title="Copy Title" content={issue.title} />
          <Action.Pop />
        </ActionPanel>
      }
    />
  );
}

interface Todo {
  id: number;
  title: string;
  completed: boolean;
}

export default function SearchIssues() {
  const { showClosed } = usePreferences<{ showClosed: boolean }>();
  const { data: issues = [], isLoading, mutate, revalidate } = usePromise(loadIssues);
  const [filter, setFilter] = useState("all");

  async function update(next: Issue[]) {
    mutate(next);
    await saveIssues(next);
  }

  async function toggle(issue: Issue) {
    const state = issue.state === "open" ? "closed" : "open";
    await update(
      issues.map((other) => (other.number === issue.number ? { ...other, state } : other)),
    );
    await showToast({ title: `${state === "open" ? "Reopened" : "Closed"} #${issue.number}` });
  }

  async function remove(issue: Issue) {
    const sure = await confirmAlert({
      title: `Delete issue #${issue.number}?`,
      message: issue.title,
      primaryAction: { title: "Delete", style: "destructive" },
    });
    if (sure) await update(issues.filter((other) => other.number !== issue.number));
  }

  async function importSample() {
    const toast = await showToast({ style: Toast.Style.Animated, title: "Fetching issues…" });
    try {
      const response = await fetch("https://jsonplaceholder.typicode.com/todos?_limit=3");
      const todos = (await response.json()) as Todo[];
      const first = Math.max(0, ...issues.map((issue) => issue.number)) + 1;
      await update([
        ...issues,
        ...todos.map((todo, index) => ({
          number: first + index,
          title: todo.title,
          body: "Imported from the sample server.",
          author: "Server",
          labels: ["imported"],
          state: todo.completed ? ("closed" as const) : ("open" as const),
          priority: "normal" as const,
          created: new Date().toISOString(),
        })),
      ]);
      toast.style = Toast.Style.Success;
      toast.title = `Imported ${todos.length} issues`;
    } catch (error) {
      toast.style = Toast.Style.Failure;
      toast.title = `Could not fetch: ${(error as Error).message}`;
    }
  }

  const shown = issues.filter(
    (issue) =>
      (showClosed || issue.state === "open") && (filter === "all" || issue.labels.includes(filter)),
  );
  const labels = [...new Set(issues.flatMap((issue) => issue.labels))].sort();

  return (
    <List
      isLoading={isLoading}
      isShowingDetail
      searchBarPlaceholder="Search issues"
      searchBarAccessory={
        <List.Dropdown tooltip="Label" value={filter} onChange={setFilter}>
          <List.Dropdown.Item value="all" title="All Labels" />
          <List.Dropdown.Section title="Labels">
            {labels.map((label) => (
              <List.Dropdown.Item key={label} value={label} title={label} />
            ))}
          </List.Dropdown.Section>
        </List.Dropdown>
      }
    >
      {(["open", "closed"] as const).map((state) => (
        <List.Section key={state} title={state === "open" ? "Open" : "Closed"}>
          {shown
            .filter((issue) => issue.state === state)
            .map((issue) => (
              <List.Item
                key={issue.number}
                id={String(issue.number)}
                title={issue.title}
                subtitle={`#${issue.number}`}
                icon={priorityIcon[issue.priority]}
                keywords={[...issue.labels, issue.author]}
                accessories={[
                  { tag: issue.labels[0] ?? "none" },
                  { date: new Date(issue.created) },
                ]}
                detail={
                  <List.Item.Detail
                    markdown={markdown(issue)}
                    metadata={<Metadata issue={issue} />}
                  />
                }
                actions={
                  <ActionPanel>
                    <Action.Push title="Open Issue" target={<IssueDetail issue={issue} />} />
                    <Action
                      title={issue.state === "open" ? "Close Issue" : "Reopen Issue"}
                      shortcut="mod+shift+x"
                      onAction={() => toggle(issue)}
                    />
                    <Action.Copy title="Copy Title" content={issue.title} shortcut="mod+c" />
                    <Action.OpenUrl
                      title="Open Discussion"
                      url={`https://example.com/issues/${issue.number}`}
                    />
                    <Action.Push
                      title="New Issue"
                      shortcut="mod+n"
                      target={<IssueForm onCreate={revalidate} />}
                    />
                    <Action title="Import Sample Issues" onAction={importSample} />
                    <Action
                      title="Delete Issue"
                      style="destructive"
                      shortcut="ctrl+x"
                      onAction={() => remove(issue)}
                    />
                  </ActionPanel>
                }
              />
            ))}
        </List.Section>
      ))}
      <List.EmptyView title="No issues" description="Create one with ⌘N" icon="🎉" />
    </List>
  );
}
