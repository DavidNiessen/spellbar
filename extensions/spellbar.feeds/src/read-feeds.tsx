// "Read Feeds": every followed feed's entries, newest first, with a detail pane. Shows the
// cached entries at once and fetches fresh ones; opening an entry marks it read.
import {
  Action,
  ActionPanel,
  List,
  open,
  showToast,
  Toast,
  updateCommandMetadata,
} from "@spellbar/api";
import { useCallback, useEffect, useState } from "react";
import {
  type Entry,
  loadSnapshot,
  readIds,
  refresh,
  type Snapshot,
  saveReadIds,
  saveSnapshot,
  settings,
  summary,
} from "./feeds";

/** "5 Dec, 14:30", or "" without a date. */
export function dateText(time: number): string {
  if (!time) return "";
  const date = new Date(time);
  const months = [
    "Jan",
    "Feb",
    "Mar",
    "Apr",
    "May",
    "Jun",
    "Jul",
    "Aug",
    "Sep",
    "Oct",
    "Nov",
    "Dec",
  ];
  const minutes = String(date.getMinutes()).padStart(2, "0");
  return `${date.getDate()} ${months[date.getMonth()]}, ${date.getHours()}:${minutes}`;
}

function markdown(entry: Entry): string {
  const byline = [entry.author, dateText(entry.date)].filter(Boolean).join(" · ");
  return `## ${entry.title}\n\n${byline ? `_${byline}_\n\n` : ""}${entry.summary || ""}`;
}

export default function ReadFeeds() {
  const [{ sources, invalid, hideRead }] = useState(settings);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [read, setRead] = useState<Set<string>>(new Set());
  const [loading, setLoading] = useState(true);
  const [feed, setFeed] = useState("all");

  const reload = useCallback(async (previous: Snapshot | null) => {
    setLoading(true);
    const next = await refresh(previous);
    await saveSnapshot(next);
    setSnapshot(next);
    setLoading(false);
    const failed = next.feeds.filter((item) => item.error);
    if (failed.length > 0) {
      await showToast({
        style: Toast.Style.Failure,
        title:
          failed.length === 1
            ? `${failed[0]?.title} did not load`
            : `${failed.length} feeds did not load`,
        message: failed.map((item) => item.error).join("; "),
      });
    }
    return next;
  }, []);

  useEffect(() => {
    let current = true;
    (async () => {
      const [cached, ids] = await Promise.all([loadSnapshot(), readIds()]);
      if (!current) return;
      setRead(ids);
      if (cached) setSnapshot(cached);
      const next = await reload(cached);
      if (current) await updateCommandMetadata({ subtitle: summary(next, ids) });
    })();
    return () => {
      current = false;
    };
  }, [reload]);

  const mark = async (ids: string[], asRead: boolean) => {
    const next = new Set(read);
    for (const id of ids) {
      if (asRead) next.add(id);
      else next.delete(id);
    }
    setRead(next);
    await saveReadIds(next);
    if (snapshot) await updateCommandMetadata({ subtitle: summary(snapshot, next) });
  };

  const entries = (snapshot?.entries ?? []).filter(
    (entry) =>
      sources.includes(entry.feed) &&
      (feed === "all" || entry.feed === feed) &&
      (!hideRead || !read.has(entry.id)),
  );
  const feeds = (snapshot?.feeds ?? []).filter((item) => sources.includes(item.source));
  const refreshAction = (
    <Action
      title="Refresh Feeds"
      icon={{ glyph: "refresh" }}
      shortcut="mod+r"
      onAction={() => reload(snapshot)}
    />
  );

  return (
    <List
      isLoading={loading}
      isShowingDetail={entries.length > 0}
      searchBarPlaceholder="Filter entries"
      searchBarAccessory={
        <List.Dropdown tooltip="Feed" value={feed} onChange={setFeed}>
          <List.Dropdown.Item value="all" title="All Feeds" />
          <List.Dropdown.Section title="Feeds">
            {feeds.map((item) => (
              <List.Dropdown.Item key={item.source} value={item.source} title={item.title} />
            ))}
          </List.Dropdown.Section>
        </List.Dropdown>
      }
    >
      <List.EmptyView
        icon={{ glyph: invalid.length > 0 ? "warning" : "rich-text" }}
        title={
          invalid.length > 0
            ? `Not a feed address: ${invalid.join(", ")}`
            : sources.length === 0
              ? "Follow a feed in Settings › Extensions › Feeds"
              : loading
                ? "Loading feeds…"
                : "Nothing new"
        }
        description="Feed addresses (RSS or Atom) or hn:top, hn:best, hn:new, hn:ask, hn:show"
        actions={<ActionPanel>{refreshAction}</ActionPanel>}
      />
      {entries.map((entry) => {
        const unread = !read.has(entry.id);
        return (
          <List.Item
            key={`${entry.feed} ${entry.id}`}
            id={entry.id}
            title={entry.title}
            icon={unread ? "🔵" : "⚪"}
            keywords={[entry.feedTitle, entry.author ?? ""]}
            accessories={[{ text: dateText(entry.date) }]}
            detail={
              <List.Item.Detail
                markdown={markdown(entry)}
                metadata={
                  <List.Item.Detail.Metadata>
                    <List.Item.Detail.Metadata.Label title="Feed" text={entry.feedTitle} />
                    {entry.author ? (
                      <List.Item.Detail.Metadata.Label title="Author" text={entry.author} />
                    ) : null}
                    <List.Item.Detail.Metadata.Label
                      title="State"
                      text={unread ? "Unread" : "Read"}
                    />
                    <List.Item.Detail.Metadata.Separator />
                    {entry.link ? (
                      <List.Item.Detail.Metadata.Link
                        title="Link"
                        text={entry.link}
                        target={entry.link}
                      />
                    ) : null}
                  </List.Item.Detail.Metadata>
                }
              />
            }
            actions={
              <ActionPanel>
                <Action
                  title="Open in Browser"
                  icon={{ glyph: "globe" }}
                  onAction={async () => {
                    await open(entry.link || entry.comments || "");
                    await mark([entry.id], true);
                  }}
                />
                {entry.comments ? (
                  <Action
                    title="Open Comments"
                    icon={{ glyph: "users" }}
                    shortcut="mod+enter"
                    onAction={async () => {
                      await open(entry.comments ?? "");
                      await mark([entry.id], true);
                    }}
                  />
                ) : null}
                <Action
                  title={unread ? "Mark as Read" : "Mark as Unread"}
                  icon={{ glyph: "eye" }}
                  shortcut="mod+shift+u"
                  onAction={() => mark([entry.id], unread)}
                />
                <Action.Copy title="Copy Link" content={entry.link} shortcut="mod+shift+c" />
                <ActionPanel.Section>
                  <Action
                    title="Mark All as Read"
                    icon={{ glyph: "list-checks" }}
                    shortcut="mod+shift+a"
                    onAction={() =>
                      mark(
                        entries.map((item) => item.id),
                        true,
                      )
                    }
                  />
                  {refreshAction}
                </ActionPanel.Section>
              </ActionPanel>
            }
          />
        );
      })}
    </List>
  );
}
