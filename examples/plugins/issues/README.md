# Issues, an example plugin

A small issue tracker kept in the plugin's own storage. It shows most of what plugins can do:

- `search-issues` (`view`): a list with sections, a detail pane with metadata, a label
  dropdown in the search bar and actions that close, copy, edit (a pushed form) and delete
  issues, the last after a confirmation. “Import Sample Issues” uses `fetch`, so the first
  time it asks whether the plugin may connect to `jsonplaceholder.typicode.com`.
- `create-issue` (`view`): a form with every field kind and validation in the plugin.
- `count-open` (`background`): runs every minute and shows the number of open issues as its
  subtitle in root search.
- `issues-menu` (`tray`): the open issues in a menu of its own in the menu bar or tray.
- Preferences: a required access token (a `password`, kept in the OS keychain) that the bar
  asks for before the first run, and the author name. Both can be changed in
  Settings › Extensions.

Run it with `pnpm --filter spellbar-example-issues dev` while Spellbar runs, or build it with
`pnpm --filter spellbar-example-issues build` and load it like the
[Hello](../hello/README.md) example.
