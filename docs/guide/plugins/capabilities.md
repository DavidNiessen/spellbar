# Capabilities

A plugin can show views, keep its own storage and cache, show toasts and HUDs and navigate
without asking anyone. Everything else is a **capability**: declared in the manifest, shown
to the user before install, approved the first time it is used, and enforced by Spellbar's
broker outside the plugin's runtime, whatever the code tries.

```json
"capabilities": {
  "network": ["api.github.com", "*.example.org"],
  "fs.read": ["~/Documents/**/*.md"],
  "clipboard": ["read", "write"],
  "notifications": true
}
```

| Capability | Example | Grants |
| --- | --- | --- |
| `network` | `["api.github.com", "*.example.org"]` | HTTP(S) and WebSocket to those hosts only |
| `fs.read`, `fs.write` | `["~/Documents/**/*.md"]` | files inside those globs; the plugin's own data folder is always allowed |
| `clipboard` | `["read", "write"]` | read or write the clipboard |
| `clipboard.history` | `true` | read the clipboard history |
| `shell` | `[{ "cmd": "git", "args": "^(status\|log)( .*)?$" }]` | run the listed programs with arguments matching the pattern |
| `selection` | `true` | read the text selected in the frontmost app |
| `apps` | `true` | list installed apps and the frontmost app |
| `windows` | `true` | read and move windows |
| `notifications` | `true` | show system notifications |
| `system.stats` | `true` | CPU, memory and network use (`getSystemStats()`) |
| `ai` | `true` | ask the model the user chose for extensions in Settings › AI (`AI.ask`, `useAI`) |
| `ai.tools` | `true` | offer [tools](ai-tools.md) to the model |
| `oauth` | `["github.com"]` | sign in with that provider through a local redirect (`OAuthClient`) |

`windows` belongs to an API that is still coming; declaring it now is accepted.

## What the user sees

1. **Before install**, the store lists every capability, with a warning for broad ones: any
   host (`"*"`), the whole home folder or disk, running programs.
2. **The first time** a command the user started uses a capability, the bar asks: Don't Allow,
   Always Allow or Allow Once. Background and tray runs never ask; they are refused until the
   user decided, so allow from a command first.
3. **An update** that adds or widens a capability installs only after the user agreed to
   what is new. Narrowing never asks.
4. **Any time**, the user can revoke a capability in Settings › Extensions or the privacy
   dashboard, which also shows every use in an audit log.

A refused call rejects with an error whose `code` is `PermissionDenied`. Handle it and tell
the user what the plugin cannot do without it.

## Declaring the right amount

- List exact hosts. `*.example.org` covers subdomains; `*` alone is reviewed strictly in the
  official marketplace.
- Prefer `Action.Copy` and `Action.Paste` to `clipboard.copy()`: the user's own action needs
  no capability.
- `spellbar-plugin lint` reports hosts your `fetch` calls and WebSockets use that `network` does not list,
  capabilities you use but did not declare, and ones you declared but never use.

In the official marketplace, `shell`, `clipboard.history`, any host and broad file access
need a maintainer's sign-off, and every pull request shows a capability diff.
