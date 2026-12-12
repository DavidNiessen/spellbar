# Hello, an example plugin

A small plugin that shows the pieces of a Glinto plugin:

- `glinto.json`, the manifest: two commands, a preference with a default, and the one
  capability it needs (`clipboard: write`).
- `src/say-hello.ts`, a `no-view` command: it reads the preference and its argument, copies
  a greeting and shows a HUD. The first copy asks whether the plugin may change the
  clipboard.
- `src/greetings.tsx`, a `view` command written with React and `@glinto/api`: a list with a
  detail pane, a dropdown in the search bar, a pushed detail view and actions.

`dist/` holds the built commands. While Glinto runs, `pnpm --filter glinto-example-hello dev`
rebuilds and reloads them on every save; `build`, `lint` and `test` work the same way, and
`pnpm --filter "./examples/plugins/*" build` builds every example.

## Try it

Add the folder to `settings.toml` in Glinto's config folder:

```toml
[plugins]
dev-folders = ["~/path/to/glinto/examples/plugins"]
```

Then type “say hello” or “greetings” in the bar. After changing the files, run
**Reload Plugins**.
