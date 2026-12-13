# Host APIs

Functions that talk to Spellbar. Everything is asynchronous unless noted; calls that need a
[capability](capabilities.md) reject with an error whose `code` is `PermissionDenied` when the
user did not allow it.

## Feedback

| API | Does |
| --- | --- |
| `showToast({ title, message, style })` | a toast in the bar's footer; `style` is `"animated"`, `"success"` or `"failure"`. Returns a `Toast` whose `style`, `title` and `message` can change later, for example when a slow request ends |
| `showHud(title)` | a short message that shows after the bar closed |
| `confirmAlert({ title, message, primaryAction: { title, style } })` | asks the user, with `style: "destructive"` for what cannot be undone; resolves to `true` when they confirmed |
| `closeBar()`, `popToRoot()` | hide the bar, or go back to root search |

```ts
const toast = await showToast({ title: "Syncing…", style: "animated" });
await sync();
toast.style = "success";
toast.title = "Synced";
```

`toast.hide()` removes it. When the bar is hidden by the time a toast changes, it shows as a
HUD instead.

## Network

`fetch`, `Headers` and `Response` work like the web's, for hosts listed in
`capabilities.network`. Redirects are not followed (the user approved the host you asked
for, not the one a redirect names), and answers are read up to 10 MB.

## Storage

| API | Does |
| --- | --- |
| `LocalStorage.getItem`, `setItem`, `removeItem`, `allItems`, `clear` | the plugin's own key-value store of strings, numbers and booleans; kept by the app |
| `new Cache({ namespace })` with `get`, `set`, `has`, `remove` | a synchronous, size-limited cache of strings; the oldest entries go first |

Neither needs a capability; users see their size in the privacy dashboard and can clear them.

## Clipboard and selection

| API | Capability |
| --- | --- |
| `clipboard.copy(text)` | `clipboard: ["write"]` |
| `clipboard.paste(text)` | `clipboard: ["write"]` |
| `clipboard.readText()` | `clipboard: ["read"]` |
| `getSelectedText()` | `selection: true` |

The `Action.Copy` and `Action.Paste` presets need no capability: the user chose them.

## Opening things

`open(target)` opens a URL or, with `fs.read` for it, a file or folder; `reveal(path)`
shows a file in the file manager.

## Commands

`launchCommand({ name, arguments })` starts another command of the plugin.
`updateCommandMetadata({ subtitle })` sets the command's subtitle in root search, typically
from a background command.

## Environment and preferences

`environment` tells the running command about itself and the app: the plugin's ID, name and
version, the command's name and mode, whether the user started it (`launchType`), the plugin
API version, the platform and whether it runs in development. `getPreferenceValues()` returns preference values by name.

## System load

`getSystemStats()` (`system.stats`) answers CPU use, memory, and network throughput, measured
by one sampler in the app that every plugin shares.

## Limits

Each plugin runs in its own runtime with 64 MB of memory, a 1 MB stack and 200 ms of continuous
CPU work before it is interrupted (time spent waiting for Spellbar does not count), and 10
seconds per command run or action. Users can raise the limits; plugins cannot. A plugin that
crashes the plugin host three times in ten minutes is turned off until the user turns it on
again.

There is no Node.js: `fs`, `child_process` and the like do not exist. Use the APIs above.

All signatures are in the [API reference](https://davidniessen.github.io/spellbar/docs/api/).
