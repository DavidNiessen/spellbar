# Hello, an example plugin

A small plugin that shows the pieces of a Glinto plugin:

- `glinto.json`, the manifest: two commands, a preference with a default, and the one
  capability it needs (`clipboard: write`).
- `dist/say-hello.js`, a `no-view` command: it reads the preference and its argument, copies
  a greeting and shows a HUD.
- `dist/greetings.js`, a `view` command: it returns a list with a detail pane and actions.

Until `@glinto/cli` builds plugins from TypeScript, the modules in `dist/` are written by hand.

## Try it

Add the folder to `settings.toml` in Glinto's config folder:

```toml
[plugins]
dev-folders = ["~/path/to/project-spotlight/examples/plugins"]
```

Then type “say hello” or “greetings” in the bar. After changing the files, run
**Reload Plugins**.
