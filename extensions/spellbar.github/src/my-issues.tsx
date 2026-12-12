// "My Issues": open issues across repositories that are assigned to the user, that they
// opened, that mention them or that they follow.
import { List, usePromise } from "@spellbar/api";
import { useState } from "react";
import { myIssues } from "./github";
import { IssueList } from "./issue-list";

const FILTERS = [
  { value: "assigned", title: "Assigned to Me" },
  { value: "created", title: "Created by Me" },
  { value: "mentioned", title: "Mentioning Me" },
  { value: "subscribed", title: "Subscribed" },
];

export default function MyIssues() {
  const [filter, setFilter] = useState("assigned");
  const { data = [], isLoading, error, revalidate } = usePromise(myIssues, [filter]);
  return (
    <IssueList
      issues={data}
      isLoading={isLoading}
      error={error}
      noun="issues"
      onReload={revalidate}
      searchBarAccessory={
        <List.Dropdown tooltip="Issues" value={filter} onChange={setFilter}>
          {FILTERS.map((option) => (
            <List.Dropdown.Item key={option.value} value={option.value} title={option.title} />
          ))}
        </List.Dropdown>
      }
    />
  );
}
