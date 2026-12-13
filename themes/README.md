# Themes

Themes of the official marketplace, one folder per theme (`themes/<id>/`), listed under
`themes` in [`spellbar-marketplace.json`](../spellbar-marketplace.json) at the repository's
root as `{ "id": "<id>", "source": "themes/<id>" }`.

A folder holds:

- `theme.json`: the theme (format and rules: [extensions.md section 7.8](../docs/spec/extensions.md#78-themes-ext-10),
  JSON Schema: [`schemas/theme.v1.json`](../schemas/theme.v1.json));
- `README.md`: what it looks like and who it is for;
- `CHANGELOG.md`: a `## <version>` section for the version in `theme.json`;
- `metadata/`: one to six landscape PNG screenshots, at least 800 px wide, under 2 MB each.

The easiest way to make one is the theme editor: Settings › Appearance › New Theme, then
**Prepare for Submission**, which writes this folder (with screenshots of each appearance) into
your clone of this repository. Check it with:

```sh
pnpm exec spellbar-plugin theme check themes/<id>
pnpm marketplace:check --plugin <id>
```

The themes here also ship with the app (Paper, Grove, Ember, Midnight); the app's copy is
read from these files at build time, so they are changed in one place. Submission rules, review
and licences are in [`extensions/CONTRIBUTING.md`](../extensions/CONTRIBUTING.md).
