# Settings and configuration files

Open Settings with ⌘, in the bar, from the tray menu, with **Open Settings** in root search or
with `spellbar://settings`. The sidebar has a search that finds every setting by name.

Pages: General, Appearance, Commands, Fallback Commands, Clipboard, Files, Browsers, Developer,
Contacts & Calendar, Window Management, Notes, Focus, Snippets, Quicklinks, Scripts &
Automations, Workflows, AI, Extensions, Store, Privacy, Advanced and About.

## Your configuration is files

Everything you set is kept in plain text files in one folder, and the settings window is a
view of them: edit a file by hand and the change applies at once; change a setting in the
window and only that value is rewritten, keeping your comments and order. A file that does not
parse is never overwritten, and the last good version stays in use until you fix it.

| File | Holds |
| --- | --- |
| `settings.toml` | general settings: hotkey, appearance, updates, clipboard, files, AI, plugins, logging |
| `commands.toml` | favorites, aliases, hotkeys, turned-off commands, scope keywords |
| `snippets.toml` | [snippets](snippets.md) and text expansion |
| `quicklinks.toml` | [quicklinks](quicklinks.md) |
| `scripts.toml` | folders of [script commands](script-commands.md) |
| `workflows/` | your [workflows](workflows.md), one TOML file each |
| `ai-commands.toml` | your [AI commands](ai.md#ai-commands) |
| `window-layouts.toml` | [custom window commands and layouts](window-management.md#the-layouts-file) |
| `widgets.toml` | the [widget](widgets.md) row, desktop widgets and the dock |
| `focus-presets.json` | [focus session](notes-and-focus.md#presets) presets |
| `file-index.ignore` | what [file search](files.md#what-is-indexed) leaves out |
| `plugins.lock` | installed plugins and themes, added marketplaces and what you allowed |
| `themes/` | themes you made |

A setting with a wrong value is reported by name with what is wrong, and its default is used.

Some `settings.toml` keys:

```toml
[general]
launch-at-login = false
show-in-tray = true
check-for-updates = true    # look for a new version once a day

[bar]
hotkey = "Alt+Space"        # "" for none
pop-to-root-after = 90      # seconds
size = "default"            # "large", "larger"
compact = false             # only the search field until you type
search-history = true       # ↑ on an empty search
context-awareness = true    # rank by the app, site or repository in front

[hyper-key]
enabled = false
key = "caps-lock"           # "right-control", "right-alt", "right-meta"
quick-press = "escape"      # "none"

[appearance]
theme = "system"            # "light", "dark"
theme-id = "spellbar.default"
reduce-motion = false

[clipboard]
history = true
keep-days = 30
max-items = 1000
recognize-text = true       # read text and QR codes in copied images

[files]
roots = ["~"]
include-hidden = false
content-index = true        # Spellbar's own index of what is inside files
content-max-mb = 25
content-excluded = ["~/Archive"]

[window-management]
gap = 8
menu-items-in-root = false  # the front app's menu items in root search

[notes]
folder = ""                 # "": notes/ in the data folder; or "~/Notes"
in-root = true              # note titles in root search

[focus]
default-minutes = 25
preset = "deep-work"        # a preset's id, or "none"
blocked-apps = "minimize"   # "quit", "warn"
do-not-disturb = true       # where the system allows it
focus-bar = true
```

## Where files live

| | Configuration | Data (history, index, models, plugins) |
| --- | --- | --- |
| macOS | `~/Library/Application Support/io.github.davidniessen.spellbar` | the same folder |
| Windows | `%APPDATA%\io.github.davidniessen.spellbar` | the same folder |
| Linux | `~/.config/io.github.davidniessen.spellbar` | `~/.local/share/io.github.davidniessen.spellbar` |

`SPELLBAR_CONFIG_DIR` and `SPELLBAR_DATA_DIR` move them (`~/` works). Settings › Sync &
Backup can also move the configuration folder; the environment variable wins when both are
set. Secrets, such as plugin passwords, the git sync token and the clipboard's encryption key,
are in the system's credential store, never in these files.

## Sync between computers

Settings › **Sync & Backup** has everything about moving settings between computers. The data
folder always stays per computer: it holds history, the file index, backups and permissions
that belong to one machine.

**Which files sync.** The page lists each file and whether it syncs, stays on this computer
(`plugins.lock`: plugins are installed per computer) or is never copied (`mcp-token`). Files
Spellbar does not know stay on this computer too.

**A synced folder.** Click **Move…** and pick a folder your sync service keeps in step. When
the folder already has settings (from your other computer), choose whether to use those or to
copy this computer's over them; the preview shows what would be replaced. Your current files
are backed up first, then Spellbar restarts. When the sync service leaves a "conflicted copy"
of a file, the page shows it with its differences, to use in place of the file or delete.

**A git repository.** Enter the repository's URL and branch and click **Connect and Sync**.
For HTTPS add an access token (kept in the system's credential store) or rely on your git
credential helper; SSH URLs use your SSH agent. Spellbar commits the synced files, pulls and
pushes, at start and every 15 minutes by default, or with **Sync Now**. When both computers
changed the same lines, nothing is written: each file is listed with both versions, and you
keep this computer's, take the other's, or edit the merged text, then **Finish Sync**.

**Settings for one computer.** Tick a group under **This Computer** and its settings are kept
in `[machine.<name>.<group>]` of `settings.toml`, so they sync without changing your other
computers. You can write such tables by hand, and `[os.macos.<group>]`, `[os.windows.<group>]`
and `[os.linux.<group>]` for each system:

```toml
[appearance]
theme = "dark"

[os.linux.bar]
hotkey = "Super+Space"

[machine.work-laptop.appearance]
theme = "light"
```

A computer's table wins over the system's, which wins over the shared one. Changes made in
Settings go to the table the value comes from.

**Import and export.** **Export…** saves every synced file in one `.spellbar-settings` file;
**Import…** shows how each file would change and imports the ones left ticked, after a
backup. Tokens and keys are never in the file.

## Backups

Spellbar backs up the configuration folder every day (1 to 168 hours, in Settings › Sync &
Backup) and before every import, restore, sync that brings changes, folder move and pack
change. A backup is skipped when nothing changed. It keeps the newest 10, then the newest of
each of the last 14 days and 8 weeks; backups you make with **Back Up Now** stay until you
delete them. **Restore…** shows what each file would go back to, and restores the ones left
ticked after backing up the current state. The backups are zip files in the data folder's
`backups/` folder (**Show Folder**).
