// A repository's open issues or pull requests, pushed from a repository row.
import { usePromise } from "@spellbar/api";
import { repositoryIssues } from "./github";
import { IssueList } from "./issue-list";

export function RepositoryIssues({ repository, pulls }: { repository: string; pulls: boolean }) {
  const {
    data = [],
    isLoading,
    error,
    revalidate,
  } = usePromise(repositoryIssues, [repository, pulls]);
  return (
    <IssueList
      issues={data}
      isLoading={isLoading}
      error={error}
      noun={pulls ? "pull requests" : "issues"}
      navigationTitle={`${repository} · ${pulls ? "Pull Requests" : "Issues"}`}
      showRepository={false}
      onReload={revalidate}
    />
  );
}
