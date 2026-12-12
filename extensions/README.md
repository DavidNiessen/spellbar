# The official marketplace

This folder is Spellbar's official marketplace. Every plugin listed here is reviewed by the
maintainers, checked by CI on every pull request and built from source; Spellbar shows its
listings with the **Official** badge. The format and the rules are in
[the extensions spec](../docs/spec/extensions.md#74-the-official-marketplace).

```
spellbar-marketplace.json     the catalogue: every plugin, in extensions/ or pinned elsewhere
extensions/
  <plugin-id>/                a plugin kept in this repository
    spellbar.json             its manifest
    src/                      its source and tests
    dist/                     what src/ builds to (CI checks that it matches)
    assets/icon.png           its 512 × 512 icon
    metadata/*.png            screenshots for the listing
    README.md, CHANGELOG.md
themes/                       themes, once themes ship (EXT-10)
```

## Plugins

| Plugin | What it does | Permissions |
| --- | --- | --- |
| [Convert](spellbar.convert) (`spellbar.convert`) | Units of length, mass, temperature, volume, data and more, from a form or one typed line. | none |
| [Feeds](spellbar.feeds) (`spellbar.feeds`) | RSS, Atom and Hacker News, refreshed in the background, with a headlines widget. | `network` (any host: the feeds you choose) |
| [GitHub](spellbar.github) (`spellbar.github`) | Repositories, issues, pull requests and notifications, with a notifications widget. | `network` (`api.github.com`) |
| [Spellbar Tips](spellbar.tips) (`spellbar.tips`) | A tip in the HUD, and a tip of the day in root search. | none |
| [System Monitor](spellbar.system-monitor) (`spellbar.system-monitor`) | CPU, memory and network charts as widgets, and a system overview. | `system.stats` |

Besides being useful, these plugins show the SDK at work: lists with detail panes, paging and
dropdowns, forms with validation, detail views, `no-view` and `background` commands, root
search subtitles, password preferences, template widgets and canvas widgets.

## Trying them

With Spellbar running, from the repository root:

```sh
pnpm install
pnpm --filter spellbar-extension-github dev     # one plugin, rebuilt and reloaded on save
```

or load all of them as development plugins in `settings.toml` and run **Reload Plugins**:

```toml
[plugins]
dev-folders = ["~/code/spellbar/extensions"]
```

To browse them the way the store shows them, add your checkout as a marketplace in
**Settings › Store › Manage › Add a Marketplace** (`/path/to/spellbar` or
`file:///path/to/spellbar`). The store reads the committed files at the checkout's current
commit and lists it as "Spellbar (copy)", not reviewed, beside the official marketplace.

## Checks

```sh
pnpm marketplace:check                              # every plugin of the catalogue
pnpm marketplace:check --plugin spellbar.github     # one plugin
pnpm marketplace:check --base origin/master         # what a pull request changes, with the
                                                    # capability diff CI posts as a comment
```

What the checks do, and everything else about submitting a plugin, is in
[CONTRIBUTING.md](CONTRIBUTING.md).
