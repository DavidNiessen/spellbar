// "My Repositories": the user's repositories, most recently pushed first, loaded a page at a
// time as the list scrolls.
import { Action, ActionPanel, List, usePromise } from "@spellbar/api";
import { useState } from "react";
import { PAGE_SIZE, type Repository, repositories } from "./github";
import { RepositoryItem } from "./repository-list";

const TYPES = [
  { value: "all", title: "All Repositories" },
  { value: "owner", title: "Owned by Me" },
  { value: "member", title: "Member Of" },
  { value: "private", title: "Private" },
  { value: "public", title: "Public" },
];

/** Loads pages 1 to `pages` of `type` and tells whether there are more. */
async function load(type: string, pages: number): Promise<{ rows: Repository[]; more: boolean }> {
  const rows: Repository[] = [];
  let more = true;
  for (let page = 1; page <= pages && more; page++) {
    const batch = await repositories(type, page);
    rows.push(...batch);
    more = batch.length === PAGE_SIZE;
  }
  return { rows, more };
}

export default function MyRepositories() {
  const [type, setType] = useState("all");
  const [pages, setPages] = useState(1);
  const { data, isLoading, error, revalidate } = usePromise(load, [type, pages]);
  const rows = data?.rows ?? [];
  const reload = (
    <Action title="Reload" icon={{ glyph: "refresh" }} shortcut="mod+r" onAction={revalidate} />
  );
  return (
    <List
      isLoading={isLoading}
      isShowingDetail={rows.length > 0}
      searchBarPlaceholder="Filter repositories"
      pagination={{
        hasMore: data?.more ?? false,
        pageSize: PAGE_SIZE,
        onLoadMore: () => setPages((count) => count + 1),
      }}
      searchBarAccessory={
        <List.Dropdown
          tooltip="Repositories"
          value={type}
          onChange={(value) => {
            setType(value);
            setPages(1);
          }}
        >
          {TYPES.map((option) => (
            <List.Dropdown.Item key={option.value} value={option.value} title={option.title} />
          ))}
        </List.Dropdown>
      }
    >
      <List.EmptyView
        icon={{ glyph: error ? "warning" : "package" }}
        title={error ? "Could not load your repositories" : "No repositories"}
        {...(error ? { description: error.message } : {})}
        actions={<ActionPanel>{reload}</ActionPanel>}
      />
      {rows.map((repository) => (
        <RepositoryItem key={repository.id} repository={repository} />
      ))}
    </List>
  );
}
