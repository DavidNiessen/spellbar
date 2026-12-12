// "Search Repositories": GitHub's repository search, as the user types.
import { List, usePromise } from "@spellbar/api";
import { useState } from "react";
import { searchRepositories } from "./github";
import { RepositoryItem } from "./repository-list";

export default function SearchRepositories({ arguments: args }: { arguments: { query?: string } }) {
  const [text, setText] = useState(args.query ?? "");
  const query = text.trim();
  const {
    data = [],
    isLoading,
    error,
  } = usePromise(searchRepositories, [query], {
    execute: query.length > 0,
  });
  const shown = query.length > 0 ? data : [];
  return (
    <List
      isLoading={isLoading}
      isShowingDetail={shown.length > 0}
      searchBarPlaceholder="Search GitHub repositories"
      onSearchTextChange={setText}
    >
      <List.EmptyView
        icon={{ glyph: error ? "warning" : "search" }}
        title={
          error
            ? "The search failed"
            : query
              ? "No repositories found"
              : "Search GitHub repositories"
        }
        description={
          error
            ? error.message
            : "Words, or qualifiers such as language:rust stars:>100 user:octocat"
        }
      />
      {shown.map((repository) => (
        <RepositoryItem key={repository.id} repository={repository} />
      ))}
    </List>
  );
}
