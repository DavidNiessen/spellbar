# Widget Examples, an example plugin

Two widgets that show the two kinds a plugin can have (see
[the widgets guide](../../../docs/guide/plugins/widgets.md)):

- **Focus** (`src/widgets/focus.tsx`), a *template* widget: React and `@spellbar/api`'s
  `Widget` templates, drawn by Spellbar in its own style. Small shows a gauge of today's focus
  against the daily goal (a widget preference), medium the week as a bar chart, large adds
  tiles. Its actions log a 25-minute session or start the day over; the history lives in the
  plugin's local storage. It renders again every hour, and whenever its state changes.
- **Orbit** (`assets/orbit/`), a *canvas* widget: an HTML page with its own script and style,
  shown in a sandboxed frame. It animates planets on a `<canvas>` and keeps a year count in
  storage through `window.spellbar`, the only way a frame reaches the app.

`dist/widgets/focus.js` is the built template widget. While Spellbar runs,
`pnpm --filter spellbar-example-widgets dev` rebuilds and reloads it on every save; `build`,
`lint` and `test` work the same way.

## Try it

Add the folder to `settings.toml` in Spellbar's config folder:

```toml
[plugins]
dev-folders = ["~/path/to/spellbar/examples/plugins"]
```

Then run **Customize Widgets** in the bar, pick Focus or Orbit from the gallery and press
Done.
