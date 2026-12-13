# Install and set up

Spellbar runs on macOS 13 or later (Apple silicon and Intel), Windows 10 22H2 and 11 (x64 and
ARM64) and Linux (X11 and Wayland; Ubuntu 22.04 or later, Fedora 40 or later, Arch and
others). It is free, and the same on every system.

## Download

Builds are published on the project's
[GitHub releases](https://github.com/DavidNiessen/spellbar/releases), each with its checksums:

| System | Files |
| --- | --- |
| macOS | a disk image (`.dmg`): open it and drag Spellbar to Applications |
| Windows | an installer: the `-setup.exe`, or the `.msi` for x64 |
| Linux | an AppImage, a `.deb` for Debian and Ubuntu, an `.rpm` for Fedora and openSUSE, for x64 (`amd64`, `x86_64`) and ARM64 (`aarch64`, `arm64`) |

Apple silicon and Intel Macs have their own disk image (`aarch64` and `x64` in the name), and
Windows on ARM uses the `arm64` installer. Each release also lists a `SHA256SUMS` file and a
build provenance attestation for every file.

With a package manager:

| System | Command |
| --- | --- |
| macOS | `brew install --cask spellbar` |
| Windows | `winget install DavidNiessen.Spellbar` |
| Arch Linux | `spellbar-bin` from the AUR, for example `yay -S spellbar-bin` |

The listings are submitted after each release, so they can lag a few days behind it. To
build Spellbar yourself, follow "Build from source" in the repository's
[README](../../README.md#build-from-source): you need Rust, Node.js and pnpm.

The `spellbar` command ([the command line](deep-links.md#the-command-line)) is the app's own
program. The `.deb` and `.rpm` packages, the AUR package and the Homebrew cask put it on your
`PATH`. Otherwise it is `Spellbar.app/Contents/MacOS/spellbar` on macOS, `spellbar.exe` in
`%LOCALAPPDATA%\Spellbar` on Windows, or the AppImage itself: link or add it to your `PATH`
if you want it there.

## The first start

The first time Spellbar starts on a computer it opens a short setup. Every step can be
skipped and changed later in Settings; closing the window keeps what you chose.

1. **Hotkey.** Pick the shortcut that opens the bar. ⌥Space is the default; the step offers
   alternatives and tells you when another app already uses one. Press it to try it out.
2. **Permissions** (macOS and Wayland). See below.
3. **File search.** Choose the folders file search indexes; your home folder by default.
4. **Clipboard history.** Turn it on or off. It is kept on this computer only, encrypted.
5. **On-device AI.** Choose whether to download the recommended model now. It is about a
   gigabyte or two and is downloaded in the background. You can do this later in
   Settings › AI.
6. **Tips.** A few keys worth knowing, then the bar opens.

Run the setup again from Settings › Advanced › Run Setup Again or with the link
`spellbar://onboarding`.

## Permissions

Spellbar asks for a permission when a feature first needs it, and explains why.

**macOS**

| Permission | Needed for |
| --- | --- |
| Accessibility | window management, pasting into other apps, snippets that expand as you type |
| Input Monitoring | snippet keywords and paste sequences (Spellbar watches for keywords, never logs what you type) |
| Full Disk Access (optional) | Safari bookmarks and history, files in protected folders |
| Contacts, Calendars (optional) | Search Contacts, My Schedule, Join Next Meeting |
| Screen Recording (optional) | windows on other Spaces in the window switcher |

The setup shows each one's status and opens the right page of System Settings. Some take
effect only after Spellbar restarts; the setup offers to restart it then.

**Windows** needs no extra permissions.

**Linux on X11** needs no extra permissions. **On Wayland**, applications cannot register
global shortcuts or move other windows by themselves. Bind a shortcut of your desktop to
`spellbar toggle` (see [the command line](deep-links.md#the-command-line)); the setup shows
how. Window management is not available on Wayland, and the clipboard is read through
Xwayland.

## Start at login and the tray icon

Settings › General turns on **Launch at Login** and the tray or menu bar icon, which has Open
Spellbar, Settings… and Quit.

## Updates

Settings › About shows your version and checks for a new one. **Check for Updates** asks
right away; when a version is available it shows what's new and **Download and Install**
downloads it, checks its signature against the key built into Spellbar and installs it. On
macOS and Linux, **Restart Spellbar** then starts the new version; on Windows the installer
restarts it.

With **Check Automatically** on (the default), Spellbar looks once a day and tells you with a
notification when there is a new version. It never installs anything without asking. Turn it
off there or with `check-for-updates = false` under `[general]` in `settings.toml`.

Copies installed with Scoop or from the AUR are kept up to date by the package manager, so
Settings › About says so instead of offering updates. The Homebrew cask and winget install the
regular app, which updates itself. Development builds don't update themselves.

## Uninstall

Remove the app the usual way for your system. Your settings, data and cache stay in their
folders (see [Settings](settings.md#where-files-live)) until you delete them; Settings ›
Privacy can clear Spellbar's data before you uninstall.
