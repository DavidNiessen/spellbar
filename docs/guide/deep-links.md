# Deep links and the command line

Every command in root search can be started from outside Spellbar: with a `spellbar://` link from
a web page, a note or another app, or with the `spellbar` command in a terminal, a script or a
keyboard shortcut of your desktop.

## Finding a command's link

Select the command in root search, open the action panel with **⌘K** (**Ctrl+K** on Windows
and Linux) and choose **Copy Deep Link**, or press **⌘⇧.** (**Ctrl+Shift+.**). If you typed
values into the command's fields, the link carries them (except passwords):

```text
spellbar://commands/web/search?query=rust%20ownership
```

Applications, commands, quicklinks, snippets, settings and script commands have links.
Calculator answers, files and folders do not.

Spellbar was called Glinto before. Links that start with `glinto://` still work for now; they
will stop working in a later release, so update links you saved.

## Links

| Link | What it does |
| --- | --- |
| `spellbar://` or `spellbar://show` | Shows the bar. |
| `spellbar://hide` | Hides the bar. |
| `spellbar://toggle` | Shows the bar, or hides it when it is in front. |
| `spellbar://search?q=calc` | Shows the bar searching for “calc”. |
| `spellbar://commands/<provider>/<key>` | Runs the command with the ID `<provider>:<key>`. |
| `spellbar://settings/<page>` | Opens Spellbar's settings at a page, such as `clipboard`; without a page, at the last one shown. |
| `spellbar://onboarding` | Runs the first-start setup again (hotkey, permissions, file search, clipboard history). |
| `spellbar://extensions/<publisher>/<plugin>/<command>` | Runs a plugin's command, such as `spellbar://extensions/acme/weather/forecast` for the plugin `acme.weather`. Spellbar asks before it runs. Arguments work as for commands. |
| `spellbar://extensions/<plugin-id>` | Opens a plugin's settings (preferences, permissions and its commands) in Settings › Extensions, such as `spellbar://extensions/acme.weather`. |
| `spellbar://store` | Opens the store in Settings. |
| `spellbar://store/<marketplace>/<plugin>` | Opens a plugin's page in the store, such as `spellbar://store/spellbar/acme.weather`. You still decide whether to install it. |

A link Spellbar cannot carry out, such as one to a command or plugin that is not installed,
says why in a message at the bottom of the screen, also when a browser or another app opened it.

Write spaces and special characters percent-encoded (`%20`) or, in values, as `+`. A command's
key may contain `/`, as script command keys do; the copied link encodes it as `%2F`.

### Filling in arguments

Commands with arguments take them as link parameters, by name or by position:

```text
spellbar://commands/web/search?query=tauri
spellbar://commands/web/search?argument1=tauri
```

The name is the argument's name: for script commands, the order of `argument1` to `argument3`
in the header. When a required argument is missing or empty, the command does not run: the bar
opens with the command selected, the values the link brought filled in, and the cursor in the
first empty field. Press ↵ when you are done.

A link with a parameter the command does not have, the same value twice, or a value a dropdown
does not offer is refused with a message at the bottom of the screen.

### Links that ask first

Any web page can open a `spellbar://` link (your browser asks you the first time), so a link
never runs something that could do harm without asking. These open the bar with the question
“Run “…” from a link?” first:

- script commands, which run code on your computer,
- system commands such as Restart, Lock Screen or Empty Trash,
- snippets, which type into the app in front,
- commands whose main action deletes something.

**Run** then starts the command as if you had pressed ↵ in the bar, so commands that always
confirm, such as Restart, still ask their own question. Applications, quicklinks, settings and
the other commands run right away.

## The command line

The `spellbar` command talks to the running app and starts it when it is not running.

| Command | What it does |
| --- | --- |
| `spellbar` | Starts Spellbar, or shows the bar. |
| `spellbar toggle` | Shows the bar, or hides it when it is in front (`spellbar --toggle` also works). |
| `spellbar show`, `spellbar hide` | Shows or hides the bar. |
| `spellbar search <query>` | Shows the bar searching for the query. |
| `spellbar run <command> [values…]` | Runs a command by its ID or link; values fill its arguments in order. |
| `spellbar choose` | Lets you pick one of the lines on standard input and prints it. |
| `spellbar settings [page]` | Opens the settings, at a page such as `general` or `fallbacks`. |
| `spellbar onboarding` | Runs the first-start setup again. |
| `spellbar <link>` | Opens a `spellbar://` link. |

```bash
spellbar run apps:org.gnome.Terminal.desktop
spellbar run web:search "rust ownership"
spellbar run 'spellbar://commands/web/search?query=rust'
spellbar search 12 usd in eur
```

The IDs are the part of a copied link after `commands/`, with the first `/` replaced by `:`
and decoded: `spellbar://commands/web/search` is `web:search`. `spellbar run` asks no extra
question for script or system commands, since only programs on your computer can use it; the
commands' own confirmations still apply.

On a Wayland desktop without the global shortcuts portal (see
[keyboard shortcuts](keyboard.md)), bind `spellbar toggle` to a key in your desktop's keyboard
settings.

### Exit codes

`spellbar toggle`, `show`, `hide`, `search` and `run` exit with 0 once the app took the request,
1 when it failed (for example, no command has that ID; the message goes to standard error and
the screen), and 2 when the command line itself is wrong.

## Choosing from a list

`spellbar choose` works like dmenu: it shows the lines it reads in the bar, lets you search them,
and prints the line you pick.

```bash
git branch --format='%(refname:short)' | spellbar choose --prompt "Switch to branch" | xargs git switch
```

| Option | Meaning |
| --- | --- |
| `-p`, `--prompt <text>` | Title and placeholder of the list. |
| `-m`, `--multi` | Mark several lines with ↵, then finish with **⌘↵** (**Ctrl+↵**). Each chosen line is printed on its own line, in input order. Without marks, the selected line is taken. |

`spellbar dmenu` is the same command. It exits with 0 after a choice, with 1 when you leave the
list (Escape, hiding the bar) or there were no lines, and with 2 on errors. Pressing Ctrl+C in
the terminal cancels the choice in the bar too.

## How it works

The app listens on a channel only your user account can reach: a socket in a private folder on
macOS and Linux, a named pipe on Windows. Nothing listens on the network. Installers register
the `spellbar://` scheme with the system; when you run Spellbar without installing it (an AppImage
or a development build), it registers the scheme when it starts.
