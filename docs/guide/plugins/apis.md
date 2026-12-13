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

`WebSocket` works like the web's too, for the same hosts (`ws:` and `wss:` URLs): `onopen`,
`onmessage`, `onerror` and `onclose` (or `addEventListener`), `send` with text or bytes,
`close(code, reason)`, `protocol` and `bufferedAmount`. The app holds the connection and
hands the plugin what arrives; binary messages arrive as `ArrayBuffer`s. A plugin keeps up to
8 connections open, each message is at most 1 MB, and a connection whose messages pile up
unread (over 1024) is closed. Connections close when the plugin is turned off, reloaded or
its data is cleared.

```ts
const socket = new WebSocket("wss://stream.example.com/prices");
socket.onmessage = (event) => setPrice(JSON.parse(event.data as string).price);
```

## Signing in

`OAuthClient` signs in to a web service with OAuth 2.0 (the authorization code flow with
PKCE), for providers listed in `capabilities.oauth`. Spellbar opens the provider's sign-in page
in the browser and receives the answer on `http://127.0.0.1:<port>/oauth/callback`, so
register your app with the provider as a public (not confidential) client with that redirect;
the provider must accept any port on the loopback address. The tokens stay in the system's
keychain under your plugin, and are refreshed when they expire.

```ts
const gitlab = new OAuthClient({
  provider: "gitlab.com",
  authorizeUrl: "https://gitlab.com/oauth/authorize",
  tokenUrl: "https://gitlab.com/oauth/token",
  clientId: "…",
  scope: "read_api",
});
const token = await gitlab.accessToken(); // signs in the first time
```

| Method | Does |
| --- | --- |
| `tokens()` | the stored tokens (refreshed when expired), or `null`; never opens the browser |
| `authorize()` | opens the sign-in page and resolves with new tokens once the user signed in (five minutes at most) |
| `accessToken()` | the stored access token, or a new sign-in |
| `refresh()` | new tokens for the refresh token now |
| `signOut()` | forgets the tokens |

Both URLs must be on the provider's host or below it, over https. Only a command the user
started, or its view in the bar, can open the sign-in page; background commands and widgets
use `tokens()`. Clearing the plugin's data in Settings › Privacy signs it out.

## AI

`AI.ask(prompt, { system, creativity })` resolves with the model's answer;
`AI.stream(prompt, options)` yields it piece by piece as it arrives (`for await`), and
`cancel()` stops it. The model is the one the user chose for **Extensions** in
Settings › AI › Providers: the on-device model unless they picked a provider. Needs the `ai`
capability. In a view, [`useAI`](hooks.md#useai) renders the answer as it arrives.

```ts
for await (const piece of AI.stream(`Translate to French: ${text}`)) {
  setTranslation((current) => current + piece);
}
```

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
seconds per command run or action. Work that takes longer, such as a sign-in or a long AI
answer, belongs in a view's loading (`usePromise`, `useAI`), which runs after the command
returned and has no such limit. Users can raise the limits; plugins cannot. A plugin that
crashes the plugin host three times in ten minutes is turned off until the user turns it on
again.

There is no Node.js: `fs`, `child_process` and the like do not exist. Use the APIs above.

All signatures are in the [API reference](https://davidniessen.github.io/spellbar/docs/api/).
