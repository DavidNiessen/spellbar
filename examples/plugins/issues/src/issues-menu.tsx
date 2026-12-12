// "Issues Menu": a tray command. Its menu lists the open issues; picking one copies its
// title.
import { clipboard, Tray, usePromise } from "@spellbar/api";
import { loadIssues } from "./store";

export default function IssuesMenu() {
  const { data: issues = [], isLoading } = usePromise(loadIssues);
  const open = issues.filter((issue) => issue.state === "open");
  return (
    <Tray title={isLoading ? "Issues" : `${open.length} open`} tooltip="Open issues">
      <Tray.Section title="Open Issues">
        {open.map((issue) => (
          <Tray.Item
            key={issue.number}
            title={`#${issue.number} ${issue.title}`}
            onAction={() => clipboard.copy(issue.title)}
          />
        ))}
      </Tray.Section>
      <Tray.Separator />
      <Tray.Item title="Refresh" onAction={() => undefined} />
    </Tray>
  );
}
