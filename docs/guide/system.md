# System commands

Common things your computer does, as commands in root search.

## Power and session

Lock Screen, Sleep, Restart, Shut Down and Log Out (Sign Out on Windows). Restart, Shut Down
and Log Out ask first.

## Everyday toggles

| Command | Notes |
| --- | --- |
| Toggle Dark Mode | switches the system's appearance |
| Empty Trash / Empty Recycle Bin | asks first; Open Trash shows it |
| Eject All Disks | removable and network disks |
| Toggle Hidden Files | in the file manager |
| Volume | set the output volume in steps, or mute it |
| Toggle Wi-Fi, Toggle Bluetooth | where the system lets apps switch them |
| Do Not Disturb, brightness, show desktop, hide other apps | where the system allows it |
| Empty Clipboard | clears what is on the clipboard |

Each command appears only on systems that support it.

## System settings

Every page of your system's settings is a command that opens it directly: Bluetooth,
Displays, Sound, Network, Keyboard and dozens more. Type part of the name, or use the `os`
scope to search only settings.

## Your automations

On macOS every shortcut in the Shortcuts app is a command, and can take input from the bar.
On Windows and Linux, [script commands](script-commands.md) fill the same role. Settings ›
Scripts & Automations lists them all; turn shortcuts out of root search with
`[automations] shortcuts-in-root = false`.

## Run

**Run** (or the `>` scope) runs a program, opens a path or settings address, or runs a shell
command, with completion and a history of what you ran.
