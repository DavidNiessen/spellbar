# Spellbar documentation

Spellbar is a keyboard launcher and command bar for macOS, Windows and Linux. Press one hotkey
and a small bar opens: type a few letters to open an app, a file or a setting, get an answer,
paste from your clipboard history, move a window or ask the on-device AI. Everything runs on
your computer, with no account and no server.

These pages are also in the repository, under `docs/guide/`, and every page has a link to
edit it.

## Use Spellbar

- [Install and set up](install.md): downloads, the first start and the permissions each
  system asks for.
- [The bar](the-bar.md): root search, actions, favorites, aliases, hotkeys, arguments,
  fallbacks and scopes.
- [Keyboard shortcuts](keyboard.md): every key in one table.
- [Accessibility](accessibility.md): keyboard-only use, screen readers, high contrast, reduced
  motion and text size.

Built-in commands:
[applications](applications.md), [files](files.md), [calculator](calculator.md),
[clipboard history](clipboard.md), [snippets](snippets.md), [quicklinks](quicklinks.md),
[window management](window-management.md), [emoji](emoji.md),
[system commands](system.md), [text tools, timers, colors and the dictionary](utilities.md),
[notes and focus sessions](notes-and-focus.md),
[bookmarks, contacts and calendars](web-and-people.md),
[projects, SSH hosts and processes](developer-tools.md), [on-device AI](ai.md) and
[widgets](widgets.md).

Make it yours: [settings and configuration files](settings.md), [themes](themes.md),
[the store](store.md), [privacy and permissions](privacy.md),
[script commands](script-commands.md), [workflows](workflows.md) and
[deep links and the command line](deep-links.md).

## Build for Spellbar

The [plugin guide](plugins/README.md) covers writing plugins in TypeScript and React, from the
first command to publishing in a marketplace. The [API reference](../../packages/api/src/index.ts)
lists everything `@spellbar/api` exports.

## Conventions

⌘ means Cmd on macOS and Ctrl on Windows and Linux, ⌥ is Option on macOS and Alt elsewhere,
and ↵ is Enter. Paths like `settings.toml` are in Spellbar's configuration folder (see
[Settings](settings.md#where-files-live)).
