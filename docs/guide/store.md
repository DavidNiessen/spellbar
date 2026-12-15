# The store

Plugins add commands, widgets and views to Spellbar; themes change how it looks. Find both in
**Settings › Store**, opened by the **Store** command in root search or the link
`spellbar://store`. The same catalogue is on the
[marketplace pages](https://davidniessen.github.io/spellbar/marketplace/) of this site.

## Where plugins come from

| Source | Shown as |
| --- | --- |
| **The official marketplace**, built into the app | "Reviewed by Spellbar": reviewed by the maintainers, built from source by CI, signed |
| **A marketplace you added**: any git repository or folder with a `spellbar-marketplace.json` | its title, "not reviewed by Spellbar" |
| **A direct install** from a git repository, a folder or a `.spellbar` file | "Installed straight from its source. Nobody reviewed it." |

The store searches every marketplace at once, filters by category, and shows a page per plugin
with its README, screenshots, commands, what it may do, its source and licence.

## Installing

**Install** downloads the plugin, checks its checksum (and, for the official marketplace, its
signed build attestation) and then shows what it may do: the websites it talks to, the files
it reads, whether it runs programs, and a warning for broad access. Nothing is installed until
you agree. A web page can link to a plugin with `spellbar://store/<marketplace>/<plugin>`,
which opens its page; you still decide.

Themes run nothing and ask for nothing, so they install without that step. **Use Theme**
switches to one.

## Updates

The store shows when a newer version is listed. An update that asks for **more** than you
allowed shows only what is new and waits for you; an update that asks for less installs
without asking. Turn on automatic updates per added marketplace under **Manage**.

## Adding a marketplace

**Manage › Add a Marketplace** takes `owner/repo` for GitHub, a git URL (HTTPS or SSH) or a
folder. Its plugins appear next to the official ones, and it refreshes once a day while
Spellbar runs. Removing it offers to uninstall its plugins or keep them.

**Manage › Install from Source** installs one plugin directly: `owner/repo#v1.0.0`, a git URL
pinned to a tag or commit, a folder with a built plugin, or a `.spellbar` file or URL.

## Uninstalling

Settings › Extensions or the plugin's store page. Leave **Also delete its data** checked to
remove what it stored.

## Packs

A pack is a set of quicklinks, snippets, scripts, AI commands, workflows, window commands and
layouts, and themes that a team keeps in a git repository, with no server. Add one under
**Store › Packs › Add a Pack** with its URL, `owner/repo` or a folder; add `#branch` or `#tag`
to follow one. The preview lists every item and whether it is new, updated or the same. When
you already have an item with the same ID, another pack owns it, or you changed it since the
pack installed it, it is marked: your version stays unless you tick it. A backup is made
before every pack change.

Packs are checked for new commits once a day, or with **Check for Updates**. **Review
Update…** shows the same preview; turn on automatic updates to install updates that need no
decision. **Remove…** takes away only the items the pack installed, and keeps the ones you
changed unless you ask. An item of yours that the pack replaced comes back as you had it, and
so does one an update drops.

To share your own, **Make a Pack…** picks items and a folder, writes them with a
`spellbar-pack.json` (described by
[`schemas/pack.v1.json`](https://davidniessen.github.io/spellbar/schemas/pack.v1.json)), commits
them and, when asked, pushes to the repository. Teammates then add its URL.

## Network

The store fetches the official catalogue when you open the store, added marketplaces when you
add or refresh them (and once a day while Spellbar runs), packages when you install, and added
packs once a day to look for updates. Everything goes over
HTTPS, through your system's proxy settings.

Want to publish your own? See [Running a marketplace](plugins/marketplaces.md) and
[the official marketplace](../../extensions/CONTRIBUTING.md).
