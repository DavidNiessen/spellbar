// "Count Open Issues": a background command. Spellbar runs it every minute (the manifest's
// interval) and on demand; it shows the count in root search.
import { updateCommandMetadata } from "@spellbar/api";
import { loadIssues } from "./store";

export default async function countOpen() {
  const issues = await loadIssues();
  const open = issues.filter((issue) => issue.state === "open").length;
  await updateCommandMetadata({ subtitle: open === 1 ? "1 open issue" : `${open} open issues` });
}
