// "My Pull Requests": open pull requests the user opened, is asked to review, is assigned
// or is mentioned in.
import { List, usePromise } from "@spellbar/api";
import { useState } from "react";
import { myPullRequests, PULL_REQUEST_FILTERS, type PullRequestFilter } from "./github";
import { IssueList } from "./issue-list";

export default function MyPullRequests() {
  const [filter, setFilter] = useState<PullRequestFilter>("created");
  const { data = [], isLoading, error, revalidate } = usePromise(myPullRequests, [filter]);
  return (
    <IssueList
      issues={data}
      isLoading={isLoading}
      error={error}
      noun="pull requests"
      onReload={revalidate}
      searchBarAccessory={
        <List.Dropdown
          tooltip="Pull requests"
          value={filter}
          onChange={(value) => setFilter(value as PullRequestFilter)}
        >
          {Object.entries(PULL_REQUEST_FILTERS).map(([value, option]) => (
            <List.Dropdown.Item key={value} value={value} title={option.title} />
          ))}
        </List.Dropdown>
      }
    />
  );
}
