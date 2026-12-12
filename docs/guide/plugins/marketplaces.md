# Running a marketplace

A marketplace is a git repository (or a folder) with a `spellbar-marketplace.json` at its root.
Anyone can add it in **Settings › Store › Manage › Add a Marketplace** by its URL, by
`owner/repo` for GitHub, or by its path. Its plugins then appear in the store next to the
official ones, marked as not reviewed by Spellbar. The exact formats are in the
[extensions spec, section 7](../../spec/extensions.md#7-sources-and-marketplaces).

## 1. Write the manifest

```sh
spellbar-plugin marketplace init --name acme-tools --title "Acme Tools" --owner Acme
```

List each plugin with its source. A plugin in the same repository is a path; a plugin
elsewhere is pinned to a commit, so the store never installs anything you did not see:

```json
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/marketplace.v1.json",
  "name": "acme-tools",
  "title": "Acme Tools",
  "owner": { "name": "Acme" },
  "plugins": [
    { "id": "acme.issues", "source": "plugins/issues", "featured": true },
    {
      "id": "acme.timer",
      "source": { "type": "github", "repo": "acme/timer", "ref": "v1.4.0", "commit": "<40 hex digits>" }
    }
  ]
}
```

Plugins are installed **built**: commit each plugin's `dist/` (`spellbar-plugin build`), or
list a `.spellbar` package with `{ "type": "bundle", "url": "https://…", "sha256": "…" }`.

```sh
spellbar-plugin marketplace check   # the manifest and every plugin it lists
```

Push it, and that's it: the app reads the manifest at the latest commit of the branch it was
added with, and fetches it again once a day. To stop a bad version, list it under `revoked`
with a reason; it stops loading wherever it was installed from your marketplace.

## 2. Publish a signed catalogue (optional)

A marketplace can also publish what the official one does: prebuilt packages, their SHA-256
and signatures, in a catalogue (`index.json`) built by CI.

```sh
spellbar-plugin marketplace keygen acme            # acme.key (secret) and acme.pub
SPELLBAR_MARKETPLACE_KEY="$(cat acme.key)" \
  spellbar-plugin marketplace build --out site/market --builder "$CI_RUN_URL"
spellbar-plugin marketplace diff old/index.json site/market/index.json   # for review
```

`build` builds and packs every plugin, writes `index.json`, `packages/*.spellbar`, their
attestations (`*.spellbar.minisig`) and `index.json.minisig`. Keep the secret key in your CI's
secret store only. Signatures are in minisign's format, so `minisign -Vm index.json -p acme.pub`
checks them too. Today the app checks signatures for the official marketplace only; added
marketplaces are pinned to a commit instead.
