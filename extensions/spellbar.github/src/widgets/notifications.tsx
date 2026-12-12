// The "GitHub Notifications" widget: the unread count when small, the latest unread
// notifications when bigger. It runs without asking, so the network must already be allowed
// (any command of the plugin asks the first time it runs).
import { Action, ActionPanel, open, usePromise, Widget, type WidgetProps } from "@spellbar/api";
import { age, notificationUrl, subjectIcon } from "../format";
import { notifications } from "../github";

const ROWS = { small: 0, medium: 3, large: 6 } as const;

export default function NotificationsWidget({ size }: WidgetProps) {
  const { data, error, revalidate } = usePromise(notifications, [false]);
  const actions = (
    <ActionPanel>
      <Action
        title="Open Notifications"
        onAction={() => open("https://github.com/notifications")}
      />
      <Action title="Reload" onAction={revalidate} />
    </ActionPanel>
  );
  if (error) {
    return (
      <Widget title="GitHub" actions={actions}>
        <Widget.Empty message={error.message} icon={{ glyph: "warning" }} />
      </Widget>
    );
  }
  const unread = (data ?? []).filter((notification) => notification.unread);
  if (size === "small") {
    return (
      <Widget title="GitHub" actions={actions}>
        <Widget.Stat
          value={data ? unread.length : "…"}
          label={unread.length === 1 ? "unread notification" : "unread notifications"}
          icon={{ glyph: "bell" }}
          tone={unread.length > 0 ? "accent" : "neutral"}
        />
      </Widget>
    );
  }
  return (
    <Widget title={`GitHub · ${unread.length} unread`} actions={actions}>
      <Widget.List empty={data ? "You're all caught up" : "Loading…"}>
        {unread.slice(0, ROWS[size]).map((notification) => (
          <Widget.List.Item
            key={notification.id}
            id={notification.id}
            title={notification.subject.title}
            subtitle={notification.repository.full_name}
            icon={subjectIcon(notification.subject.type)}
            accessory={age(notification.updated_at)}
            actions={
              <ActionPanel>
                <Action
                  title="Open in Browser"
                  onAction={() => open(notificationUrl(notification))}
                />
              </ActionPanel>
            }
          />
        ))}
      </Widget.List>
    </Widget>
  );
}
