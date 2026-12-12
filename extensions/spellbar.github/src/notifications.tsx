// "Notifications": the user's GitHub notifications by repository. Opening one marks it read.
import { Action, ActionPanel, List, open, showToast, Toast, usePromise } from "@spellbar/api";
import { useState } from "react";
import { age, notificationUrl, reasonText, subjectIcon } from "./format";
import { markAllRead, markRead, type Notification, notifications } from "./github";

/** The notifications grouped by repository, in the order GitHub gave them. */
export function byRepository(list: Notification[]): [string, Notification[]][] {
  const groups = new Map<string, Notification[]>();
  for (const notification of list) {
    const name = notification.repository.full_name;
    groups.set(name, [...(groups.get(name) ?? []), notification]);
  }
  return [...groups];
}

export default function Notifications() {
  const [show, setShow] = useState("unread");
  const {
    data = [],
    isLoading,
    error,
    mutate,
    revalidate,
  } = usePromise(notifications, [show === "all"]);

  const markOne = async (notification: Notification) => {
    await markRead(notification.id);
    mutate(
      show === "all"
        ? data.map((other) => (other.id === notification.id ? { ...other, unread: false } : other))
        : data.filter((other) => other.id !== notification.id),
    );
  };

  const openAndMark = async (notification: Notification) => {
    await open(notificationUrl(notification));
    if (notification.unread) await markOne(notification);
  };

  const markEverything = async () => {
    const toast = await showToast({ style: Toast.Style.Animated, title: "Marking all as read…" });
    try {
      await markAllRead();
      mutate(show === "all" ? data.map((other) => ({ ...other, unread: false })) : []);
      toast.style = Toast.Style.Success;
      toast.title = "All notifications marked as read";
    } catch (failure) {
      toast.style = Toast.Style.Failure;
      toast.title = "Could not mark them as read";
      toast.message = (failure as Error).message;
    }
  };

  const reload = (
    <Action title="Reload" icon={{ glyph: "refresh" }} shortcut="mod+r" onAction={revalidate} />
  );
  return (
    <List
      isLoading={isLoading}
      searchBarPlaceholder="Filter notifications"
      searchBarAccessory={
        <List.Dropdown tooltip="Notifications" value={show} onChange={setShow}>
          <List.Dropdown.Item value="unread" title="Unread" />
          <List.Dropdown.Item value="all" title="All Recent" />
        </List.Dropdown>
      }
    >
      <List.EmptyView
        icon={{ glyph: error ? "warning" : "bell" }}
        title={error ? "Could not load your notifications" : "You're all caught up"}
        {...(error ? { description: error.message } : {})}
        actions={<ActionPanel>{reload}</ActionPanel>}
      />
      {byRepository(data).map(([repository, items]) => (
        <List.Section key={repository} title={repository} subtitle={String(items.length)}>
          {items.map((notification) => (
            <List.Item
              key={notification.id}
              id={notification.id}
              title={notification.subject.title}
              subtitle={reasonText(notification.reason)}
              icon={subjectIcon(notification.subject.type)}
              keywords={[repository, notification.subject.type, notification.reason]}
              accessories={[
                ...(notification.unread ? [{ tag: "Unread" }] : []),
                { text: age(notification.updated_at), tooltip: notification.updated_at },
              ]}
              actions={
                <ActionPanel>
                  <Action
                    title="Open in Browser"
                    icon={{ glyph: "globe" }}
                    onAction={() => openAndMark(notification)}
                  />
                  {notification.unread ? (
                    <Action
                      title="Mark as Read"
                      icon={{ glyph: "eye" }}
                      shortcut="mod+enter"
                      onAction={() => markOne(notification)}
                    />
                  ) : null}
                  <Action.Copy
                    title="Copy Link"
                    content={notificationUrl(notification)}
                    shortcut="mod+shift+c"
                  />
                  <ActionPanel.Section>
                    <Action
                      title="Mark All as Read"
                      icon={{ glyph: "list-checks" }}
                      shortcut="mod+shift+a"
                      onAction={markEverything}
                    />
                    {reload}
                  </ActionPanel.Section>
                </ActionPanel>
              }
            />
          ))}
        </List.Section>
      ))}
    </List>
  );
}
