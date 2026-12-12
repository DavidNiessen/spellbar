// "Refresh Feeds": fetches every feed in the background, keeps the entries for the list and
// the widget, and shows the unread count in root search.
import { updateCommandMetadata } from "@spellbar/api";
import { loadSnapshot, readIds, refresh, saveSnapshot, summary } from "./feeds";

export default async function RefreshFeeds() {
  const next = await refresh(await loadSnapshot());
  await saveSnapshot(next);
  await updateCommandMetadata({ subtitle: summary(next, await readIds()) });
}
