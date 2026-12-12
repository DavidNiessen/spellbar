# Hello, an example plugin

A small plugin that shows the pieces of a Spellbar plugin:

- `spellbar.json`, the manifest: two commands, a preference with a default, and the one
  capability it needs (`clipboard: write`).
- `src/say-hello.ts`, a `no-view` command: it reads the preference and its argument, copies
  a greeting and shows a HUD. The first copy asks whether the plugin may change the
  clipboard.
- `src/greetings.tsx`, a `view` command written with React and `@spellbar/api`: a list with a
  detail pane, a dropdown in the search bar, a pushed detail view and actions.

`dist/` holds the built commands. While Spellbar runs, `pnpm --filter spellbar-example-hello dev`
rebuilds and reloads them on every save; `build`, `lint` and `test` work the same way, and
`pnpm --filter "./examples/plugins/*" build` builds every example.

## Try it

Add the folder to `settings.toml` in Spellbar's config folder:

```toml
[plugins]
dev-folders = ["~/path/to/spellbar/examples/plugins"]
```

Then type “say hello” or “greetings” in the bar. After changing the files, run
**Reload Plugins**.
