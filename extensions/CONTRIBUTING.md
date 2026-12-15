# Submitting a plugin to the official marketplace

Thank you for building for Spellbar. This page is everything a submission needs: how to make
the plugin, the quality bar, the review checklist and the policies. The contract a plugin
runs under is in [the extensions spec](../docs/spec/extensions.md); the
[plugin guide](../docs/guide/plugins/getting-started.md) walks through writing one.

## Two ways to submit

Both get the same checks and the same review.

1. **In this repository.** The plugin's source lives in `extensions/<plugin-id>/` and is
   maintained here, by you and the maintainers. Best for plugins that should stay working as
   Spellbar changes.
2. **From your repository.** You keep the source; the catalogue points at a release of it,
   pinned to a tag **and** the commit the tag names:

   ```json
   {
     "id": "acme.timer",
     "source": { "type": "github", "repo": "acme/spellbar-timer", "ref": "v1.4.0", "commit": "3f9c2e1d4b5a69788766554433221100ffeeddcc" },
     "maintainers": ["acme-dev"]
   }
   ```

   `type` is `github` (`repo` is `owner/name`) or `git` (`url` is an `https://` git URL,
   without credentials). The plugin's `spellbar.json` is at the root of the repository. An
   update is a pull request that changes `ref` and `commit`.

## 1. Create the plugin

From the repository root, with the plugin tool that comes with it:

```sh
pnpm install
node packages/cli/bin/spellbar-plugin.js create extensions/acme.timer --template list
pnpm install                                   # links the new plugin into the workspace
pnpm --filter <package-name> dev               # build on save, reload in the running app
```

`create` asks for the name, ID, author, description, template and first command; the
templates are `list`, `detail`, `form`, `no-view`, `background`, `tray`, `widget` and
`canvas-widget`. In this repository it links `@spellbar/api` and `@spellbar/cli` from the
workspace. Delete the generated `biome.json` and `.gitignore`: the repository's own apply, and
`tsconfig.json` may extend `../../tsconfig.base.json` like the other plugins here.

Then:

1. Write the commands and their tests (`src/*.test.ts[x]` with `@spellbar/api/testing`).
2. Replace `assets/icon.png` with a 512 × 512 icon of your own.
3. Take one to six screenshots of the plugin in the bar (PNG, landscape and at most 2.4 times
   as wide as high, at least 800 px wide, under 2 MB each) into `metadata/`, named in the order they should appear
   (`1-search.png`, `2-detail.png`).
4. Write the README and the CHANGELOG (see the quality bar).
5. Build and commit `dist/`: `pnpm --filter <package-name> build`.
6. Add the plugin to `spellbar-marketplace.json` at the repository's root as
   `{ "id": "<id>", "source": "extensions/<id>" }` (the list is sorted by ID) and run
   `pnpm marketplace:check --write-codeowners`.
7. Run `pnpm marketplace:check --plugin <id>` until it passes, and open a pull request with the
   **Plugin submission** template (`?template=plugin.md` on the pull request URL).

## 2. Naming

- **ID**: lowercase reverse-DNS, `<publisher>.<plugin>` (`acme.timer`), at most 64
  characters, unique in the marketplace. The publisher part is yours: your GitHub user or
  organisation name, not someone else's brand. `spellbar.*` is reserved for plugins the
  maintainers publish.
- **Name**: what the plugin is about, in title case (`Timer`, `Linear Issues`). No "Spellbar"
  in it unless it is about Spellbar itself, no version numbers, no "Plugin" or "Extension".
- **Commands**: verb first and specific (`Search Issues`, `Create Issue`, `Start Timer`), so
  they read well in root search next to every other command. Background commands describe what
  they keep up to date.
- A plugin for a service names the service plainly. It must not look official for a service
  that did not publish it: say "for GitHub", don't use the service's logo as the icon.

## 3. Quality bar

A plugin is accepted when it is something people will rely on:

- **It works on every platform it lists** in `platforms` (all three when left out). If a
  command only makes sense on one system, list only that one.
- **It fails well.** Missing tokens, network errors, rate limits and empty results show an
  empty view or toast that says what happened and what to do; nothing throws into the bar.
- **It is fast.** Views render something at once (`isLoading` while data loads), lists load in
  pages when they are long, background commands and widgets do as little as they can.
- **It is tested.** Tests cover the commands' main paths and their failures with the mock
  host; `spellbar-plugin test` passes.
- **It is readable.** TypeScript (or JavaScript) as written by people: no minified, generated
  or obfuscated code in `src/`, no code built from text. Pure-JS npm packages are fine; they
  are bundled at build time.
- **It is documented.** The README says what each command and widget does, how to set the
  plugin up (tokens, settings) and, under a `## Permissions` heading, why each capability is
  needed. The CHANGELOG has a section for the version being submitted.
- **It looks like Spellbar.** Use the SDK's components and widget templates; canvas widgets
  only for visuals templates can't express.

## 4. Capabilities

Ask for as little as the plugin needs; every capability is shown to users before they install
it and asked about on first use.

- `network`: list the exact hosts (`api.example.com`). `*` (any host) is only for plugins
  whose hosts the user chooses, such as a feed reader, and needs a maintainer's sign-off.
- `fs.read` / `fs.write`: the narrowest globs that work. The whole home folder or disk needs a
  maintainer's sign-off and is rarely accepted.
- `shell`: only listed executables, with an argument pattern as narrow as possible; always
  needs a maintainer's sign-off.
- `clipboard`, `selection`, `system.stats`, `notifications` and the rest: only when the code
  calls the API that needs them. Actions the user picks (`Action.Copy`, `Action.Paste`,
  opening links) need none.

A maintainer who accepts a broad grant (any host, the whole home folder or disk, `shell`,
`clipboard.history`) records it in the plugin's catalogue entry, with why the plugin needs it:

```json
{
  "id": "spellbar.feeds",
  "source": "extensions/spellbar.feeds",
  "signOffs": { "network": "Fetches the feeds at the addresses the user enters." }
}
```

`spellbar-marketplace.json` is owned by the maintainers, so only they can add one. CI warns
about a broad grant without a sign-off and about a sign-off the plugin no longer needs.

The README's **Permissions** section names every capability in backticks and says what it is
used for and what is never done with it. CI fails without it.

An update that widens a capability (a new host, a new capability) is labelled
`capabilities-widened` and always needs a maintainer, even for plugins whose authors can
approve their own updates. Installed copies update disabled until each user approves the
change.

## 5. Licensing

- Plugins are open source under a licence that may be distributed with this MIT-licensed
  repository: `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `0BSD`, `MPL-2.0`,
  `Unlicense`, `CC0-1.0`, `Zlib`, `BlueOak-1.0.0`, `MIT-0` or `Python-2.0`. Strong copyleft
  (GPL, AGPL, LGPL) is not accepted: the built bundle combines the plugin with the SDK.
- The licence in `spellbar.json` and `package.json` is the same SPDX expression.
- A plugin in this repository under another licence than MIT carries its `LICENSE` text; an
  external plugin always does.
- Every package the plugin bundles (its `dependencies`, and theirs) is under an accepted
  licence. `devDependencies` are not shipped and are not checked.
- By submitting, you confirm that you may publish the code, icon and screenshots under that
  licence.

## 6. What CI checks

`pnpm marketplace:check` runs exactly what CI runs (`.github/workflows/marketplace.yml`). For
every changed plugin, in this repository or fetched at its pinned commit:

| Check | Fails when |
| --- | --- |
| Catalogue | the entry is malformed, the ID is taken, the list is not sorted, an external entry is not pinned to a tag and a full commit (or the tag does not name that commit), a folder has no entry, `CODEOWNERS` is out of date |
| Manifest | `spellbar.json` breaks the schema or the app's rules (`spellbar-plugin lint`) |
| Lint | Biome finds problems, the icon is not square or too small, the README is missing, the code uses a capability it does not declare or fetches a host it does not list, imports Node built-ins |
| Types | `tsc` fails |
| Tests | there are none, or `spellbar-plugin test` fails |
| Reproducible build | two builds of the same source give different packages, or the committed `dist/` is not what `src/` builds to |
| Static checks | minified or obfuscated code, `eval`, `new Function`, string timers or computed `import()`, web requests to undeclared hosts, remote resources in canvas pages, secrets, native code, files over the size limits (256 KB per source file, 1 MB per built module, 5 MB per package) |
| Assets | no screenshots or the wrong size, the CHANGELOG has no section for the version, the README has no Permissions section for a declared capability |
| Licence | as in section 5 |

External plugins are fetched at the pinned commit without running any of their scripts; their
dependencies are installed with scripts off and the marketplace's own SDK.

CI also posts a comment on the pull request with each plugin's result, its package's SHA-256
and the **capability diff** against the base branch, and labels the pull request:
`new-plugin`, `capabilities-widened`, `maintainer-review` (shell, broad file access, any host,
clipboard history, or a new external commit) and `checks-failed`.

## 7. Review

A maintainer reviews every new plugin and every pull request labelled `maintainer-review` or
`capabilities-widened`. Reviewers go through this list; please go through it yourself first.

- [ ] The plugin does what its README says, on each platform it lists.
- [ ] Every capability is needed, as narrow as it can be, and explained under **Permissions**.
- [ ] Network requests go only to the hosts the plugin is about; nothing is sent that the
      user would not expect (no analytics, no tracking).
- [ ] Secrets are `password` preferences; nothing sensitive is logged or stored in plain
      `LocalStorage`.
- [ ] Errors, empty states and slow networks are handled.
- [ ] Names follow section 2; the icon and screenshots are the plugin's own.
- [ ] The code is readable and does nothing surprising for its purpose.
- [ ] Tests cover the main paths.

Expect a first review within a week. After that, in-repository plugins with `maintainers` in
the catalogue can be updated with the approval of one of their maintainers (see
`.github/CODEOWNERS`), except for widened capabilities.

## 8. Maintainers and ownership

`maintainers` in a catalogue entry lists the GitHub users who look after the plugin. For a
plugin in this repository they become its code owners next to the repository's maintainers,
through the generated block of `.github/CODEOWNERS` (`pnpm marketplace:check
--write-codeowners` rewrites it; CI fails when it is out of date). Add yourself when you
submit; add co-maintainers any time.

## 9. Removal and reporting

- A plugin may be removed, or a version revoked through `revoked` in the catalogue, when it
  breaks for long and nobody fixes it, when its service is gone, when it breaks these rules,
  or when it harms users. Authors are asked first unless users are at risk.
- **Report a malicious or dangerous plugin privately**, through GitHub's private
  vulnerability reporting on this repository (Security › Report a vulnerability), not in a
  public issue. Say which plugin and version, and what it does.
- Anything else (a broken plugin, a feature request) is an issue on this repository, or on the
  plugin's own repository for external plugins.

## 10. Themes

Themes are submitted the same way, in this repository only: a folder `themes/<theme-id>/`
and an entry `{ "id": "<theme-id>", "source": "themes/<theme-id>" }` under `themes` in
`spellbar-marketplace.json`, sorted by ID. See [`themes/README.md`](../themes/README.md) for
the folder and [the extensions spec](../docs/spec/extensions.md) (section 7.8) for the format.

- **Make it in the editor.** Settings › Appearance › New Theme, then Prepare for Submission
  writes the folder with screenshots of each appearance drawn from the live preview.
- **Contrast is not negotiable.** `theme check` refuses text that cannot be read and warns
  below WCAG AA; a submission has no warnings. A theme that says it is for high contrast meets
  AAA.
- **Name it for how it looks**, not after a brand, a product or another app's look.
- **Licence**: one of the licences in section 5, in `license` of `theme.json` or a `LICENSE`.
- CI checks the theme file, the README, the changelog section for the version, the
  screenshots and the licence (`pnpm marketplace:check --plugin <theme-id>` runs the same).
  Themes run nothing, so there is no build or capability review; a maintainer looks at the
  screenshots and the preview in the store of a branch checkout.
