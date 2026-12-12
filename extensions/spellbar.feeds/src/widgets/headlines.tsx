// The "Headlines" widget: the newest unread entries from the cache the background refresh
// keeps, fetched here only when there is none yet.
import { Action, ActionPanel, open, usePromise, Widget, type WidgetProps } from "@spellbar/api";
import { loadSnapshot, readIds, refresh, saveSnapshot, unreadCount } from "../feeds";

const ROWS = { small: 0, medium: 4, large: 8 } as const;

async function load() {
  const read = await readIds();
  let snapshot = await loadSnapshot();
  if (!snapshot) {
    snapshot = await refresh(null);
    await saveSnapshot(snapshot);
  }
  return { snapshot, read };
}

export default function Headlines({ size }: WidgetProps) {
  const { data, error } = usePromise(load);
  if (error) {
    return (
      <Widget title="Headlines">
        <Widget.Empty message={error.message} icon={{ glyph: "warning" }} />
      </Widget>
    );
  }
  const unread = data ? data.snapshot.entries.filter((entry) => !data.read.has(entry.id)) : [];
  if (size === "small") {
    return (
      <Widget title="Headlines">
        <Widget.Stat
          value={data ? unreadCount(data.snapshot, data.read) : "…"}
          label="unread"
          icon={{ glyph: "rich-text" }}
          tone={unread.length > 0 ? "accent" : "neutral"}
        />
      </Widget>
    );
  }
  return (
    <Widget title="Headlines">
      <Widget.List empty={data ? "Nothing new" : "Loading…"}>
        {unread.slice(0, ROWS[size]).map((entry) => (
          <Widget.List.Item
            key={`${entry.feed} ${entry.id}`}
            id={entry.id}
            title={entry.title}
            subtitle={entry.feedTitle}
            actions={
              <ActionPanel>
                <Action
                  title="Open in Browser"
                  onAction={() => open(entry.link || entry.comments || "")}
                />
                {entry.comments ? (
                  <Action title="Open Comments" onAction={() => open(entry.comments ?? "")} />
                ) : null}
              </ActionPanel>
            }
          />
        ))}
      </Widget.List>
    </Widget>
  );
}
