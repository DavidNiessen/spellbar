# Feeds

Read RSS and Atom feeds and Hacker News in the bar. Feeds refresh in the background, the
unread count shows in root search, and a widget keeps the headlines in view.

![Read Feeds](metadata/1-read-feeds.png)

## Commands

| Command | What it does |
| --- | --- |
| **Read Feeds** | Every followed feed's entries, newest first, with the summary in a detail pane. Pick one feed in the dropdown. ↵ opens an entry and marks it read, ⌘↵ opens its comments (Hacker News and feeds that link a discussion). Mark entries read or unread one by one or all at once. |
| **Refresh Feeds** | Runs every 15 minutes: fetches every feed, keeps the entries for the list and the widget, and shows "12 unread in 3 feeds" under **Read Feeds** in root search. |

## Widget

**Headlines** lists the newest unread entries (medium and large) or counts them (small). It
reads what the background refresh fetched, so it costs nothing between refreshes.

## Settings

Settings › Extensions › Feeds:

- **Feeds**: addresses of RSS or Atom feeds, separated by spaces or commas. `hn:top`,
  `hn:best`, `hn:new`, `hn:ask` and `hn:show` read Hacker News through its official API. The
  default is `hn:top`.
- **Entries per Feed**: 10, 30 or 60.
- **Read Entries**: hide entries you have read.

A feed that cannot be loaded keeps its last entries and is named in a toast; the subtitle in
root search counts the feeds that failed.

## Permissions

- `network` (`*`): feeds live on any server, and you choose them. The plugin only fetches the
  addresses in its **Feeds** setting and `hacker-news.firebaseio.com` for the `hn:` lists, never
  anything else, and sends nothing but the request for the feed. Because the hosts are yours to
  pick, the manifest cannot list them, so Spellbar shows this permission with a warning.

The background refresh and the widget never ask for permission themselves: allow the network
once when **Read Feeds** first runs.

## Development

```sh
pnpm --filter spellbar-extension-feeds dev
pnpm --filter spellbar-extension-feeds test
pnpm marketplace:check --plugin spellbar.feeds
```
