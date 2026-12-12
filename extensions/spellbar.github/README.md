# GitHub

Your GitHub repositories, issues, pull requests and notifications in the bar, and a widget
with what is unread.

![The GitHub commands in root search](metadata/1-commands.png)

## Commands

| Command | What it does |
| --- | --- |
| **My Repositories** | Your repositories, most recently pushed first, loaded a page at a time. Filter by owned, member, private or public. Each row has a detail pane (stars, forks, language, open issues) and actions to open it, copy its clone or SSH URL, and show its open issues or pull requests. |
| **Search GitHub Repositories** | GitHub's repository search as you type; qualifiers such as `language:rust stars:>100` work. Takes the search as an argument. |
| **My Issues** | Open issues assigned to you, opened by you, mentioning you or that you follow, across every repository. |
| **My Pull Requests** | Open pull requests you opened, that wait for your review, are assigned to you or mention you. |
| **GitHub Notifications** | Your notifications by repository. Opening one marks it read; **Mark All as Read** clears the inbox. |
| **Create GitHub Issue** | A form for a new issue in one of your repositories, optionally opened in the browser afterwards. |
| **Count Unread GitHub Notifications** | Runs every five minutes and shows the unread count under the command in root search. |

## Widget

**GitHub Notifications** shows the unread count when small and the latest unread notifications
when medium or large; ↵ on a row opens it.

## Setup

The plugin asks for a personal access token the first time a command runs. Create one at
GitHub › Settings › Developer settings:

- a **classic token** with the `repo` and `notifications` scopes, or
- a **fine-grained token** with read access to *Metadata*, *Issues* and *Pull requests*
  (and write access to *Issues* to create issues). Fine-grained tokens cannot read
  notifications yet; use a classic token for the notification commands and the widget.

The token is kept in the system keychain and only ever sent to `api.github.com`. Change it in
Settings › Extensions › GitHub.

## Permissions

- `network` (`api.github.com`): every command talks to the GitHub REST API, and only to it.
  Links to github.com open in your browser, which needs no permission.

The background command and the widget never ask for permission themselves: allow the network
once from any command (the first run asks).

## Development

This plugin lives in the Spellbar repository. From the repository root:

```sh
pnpm install
pnpm --filter spellbar-extension-github dev    # build on save, reload in the running app
pnpm --filter spellbar-extension-github test
pnpm marketplace:check --plugin spellbar.github
```
