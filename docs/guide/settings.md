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
| `commands.toml` | favorites, aliases, hotkeys and their mode, turned-off commands, scope keywords, [launch options of apps](applications.md#launch-options-and-presets) |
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

## Settings for one system

Any table of `settings.toml` can be overridden for one operating system in `[os.macos]`,
`[os.windows]` or `[os.linux]`. A key there wins over the same key in the shared table on that
system; the other systems' overrides are kept but not used, so one synced file serves every
computer:

```toml
[bar]
hotkey = "Alt+Space"

[os.macos.bar]
hotkey = "Super+Space"      # on macOS only

[os.linux.files]
roots = ["~", "/data"]
```

The settings window marks an overridden setting with “macOS only” (or Windows, Linux), and
changing it there changes the override. **Use Shared Value** removes the override, so the
shared value applies again. Keys Spellbar does not know are reported in every system's
override; wrong values only in the one for the system you are on.

## Commands and extensions

Settings › Commands lists every command and app with its alias, hotkey and whether root search
shows it. Applications with a hotkey choose **Open** or **Toggle** (hide the app when it is in
front), and **Launch…** sets their [launch options](applications.md#launch-options-and-presets).
Settings › Extensions shows the same settings for each plugin command, next to the command's
own preferences, under the plugin in the tree.

## Where files live

| | Configuration | Data (history, index, models, plugins) |
| --- | --- | --- |
| macOS | `~/Library/Application Support/io.github.davidniessen.spellbar` | the same folder |
| Windows | `%APPDATA%\io.github.davidniessen.spellbar` | the same folder |
| Linux | `~/.config/io.github.davidniessen.spellbar` | `~/.local/share/io.github.davidniessen.spellbar` |

`SPELLBAR_CONFIG_DIR` and `SPELLBAR_DATA_DIR` move them. Secrets, such as plugin passwords and
the clipboard's encryption key, are in the system's credential store, never in these files.

## Sync between computers

Point the configuration folder at a synced folder or a git repository, and your settings,
snippets, quicklinks and commands follow you. The data folder stays per computer: it holds
history, the file index and permissions that belong to one machine.
