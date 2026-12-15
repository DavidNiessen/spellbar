# Applications

Every installed application is in root search: macOS apps, Windows programs and Store apps,
and Linux `.desktop` entries including Flatpak and Snap. Type part of the name and press ↵.
Spellbar notices apps you install or remove while it runs.

## Actions

| Action | Key |
| --- | --- |
| Open | ↵ |
| Open with “*preset*” (one per [launch preset](#launch-options-and-presets)) | ⌘K |
| Run as Administrator (Windows and Linux) | ⌘⇧↵ |
| Show in File Manager | ⌘⇧F |
| Copy Path | ⌘⇧C |
| Quit | ⌃⇧Q |
| Force Quit… (asks first) | ⌃⇧X |
| Add to Favorites, Set Alias…, Set Hotkey… | ⌘K |
| Copy Deep Link | ⌘⇧. |

**Quit** asks the app to quit the way its own Quit command does, so it may ask to save your
work: on macOS through the app itself, on Windows by closing its windows, on Linux with
`SIGTERM`. **Force Quit…** ends it at once (`forceTerminate`, `TerminateProcess`, `SIGKILL`)
after you confirm. Both say so when the app is not running.

**Run as Administrator** starts the app with administrator rights: on Windows through the
consent prompt (Start menu programs; Store apps cannot run elevated), on Linux through polkit's
`pkexec`, which must be installed (Flatpak and Snap apps cannot run elevated). macOS has no
supported way to start an app bundle as another user, so the action is not offered there.

## A hotkey for an app

**Set Hotkey…** on an application records a global shortcut. In Settings › Commands choose
what it does when the app is already in front: open it (the default) or **toggle** it, which
hides the app's windows so the same key brings it up and puts it away.

## Launch options and presets

In Settings › Commands, the **Launch Options** button (sliders) next to an application sets how
it starts: extra arguments (quoted like a shell command line), environment variables
(`NAME=value`, one per line), a working folder and, where the system allows it, administrator
rights. Open, the app's alias and its hotkey all start it this way. **Add Preset** adds named
ways to start it, each an **Open with “…”** action in the bar. They are kept in
`commands.toml`:

```toml
[commands."apps:firefox.desktop"]
arguments = ["--new-window"]
environment = { MOZ_ENABLE_WAYLAND = "1" }
working-directory = "~/projects"
run-as-administrator = false

[[commands."apps:firefox.desktop".presets]]
name = "Work Profile"
arguments = ["-P", "work"]
```

Arguments reach a macOS app only when it starts; an app that is running already is brought to
the front as it is. Windows Store apps accept arguments but no environment or working folder.

## Running processes

**Search Processes** lists what runs on the computer with its CPU and memory use and the TCP
ports it listens on, refreshed every two seconds. Processes of an installed app are grouped
under the app with its icon. Actions quit a process, force quit it, or force quit it with
its child processes; each asks first. See also [developer tools](developer-tools.md).
